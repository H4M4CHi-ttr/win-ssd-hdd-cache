# Public review uses generated expectations, not captured bytes.
# One packet and one producer per synthetic issue. Neither order nor status is a key.
# The two producer permutations are enumerated without the hidden issue labels.
$ErrorActionPreference='Stop'
function Get-Projection198($tag,$width){
    $fields=$tag.Split('/')
    if($fields.Count -ne 3){throw 'invalid fixture'}
    return ($fields[0..($width-1)] -join '/')
}
function Measure-Matching198($packets,$producers,$complete){
    if(!$complete -or $packets.Count -ne 2 -or $producers.Count -ne 2){return 'hold'}
    $valid=@()
    foreach($i in 0,1){
        if($packets[0] -ceq $producers[$i] -and $packets[1] -ceq $producers[1-$i]){$valid+=$i}
    }
    if($valid.Count -ne 1){return 'hold'}
    return "producer$($valid[0])"
}
# Tag order in this test only: request / generation / issuer incarnation.
$variants=@(
    @('distinct_id','10/8/4',1),
    @('same_issuer_reuse','9/9/4',2),
    @('simultaneous_issuers','9/8/5',3),
    @('same_issuer_generation_reused','9/8/4',4)
)
$rows=foreach($file in 'source_owner.txt','late_source.txt'){
    $name=$null
    $events=@()
    foreach($line in Get-Content -LiteralPath (Join-Path $PSScriptRoot "../target/public-inputs/$file")){
        if($line -cmatch '^case (.+)$'){$name=$Matches[1];$events=@()}
        if($line -cmatch '^(packet \d+ \d+|producer)$'){$events+=$line}
        if($line -cnotmatch '^end '){continue}
        if($name -eq 'withdraw'){
            if(($events -join '|') -ne 'producer'){throw 'withdraw'}
            continue
        }
        if($events.Count -ne 2 -or $events -cnotcontains 'producer'){throw 'no pair'}
        foreach($v in $variants){
            foreach($width in 1,2,3){
                $keys=@((Get-Projection198 '9/8/4' $width),(Get-Projection198 $v[1] $width))
                $perms=@();$answers=@()
                foreach($swap in 0,1){
                    $prod=@($keys[$swap],$keys[1-$swap])
                    $view=foreach($e in $events){
                        $tags=if($e -ceq 'producer'){$prod}else{$keys}
                        foreach($tag in $tags){"$e key=$tag"}
                    }
                    $perms+=($view -join '|')
                    $ans=Measure-Matching198 $keys $prod $true
                    $answers+=$ans
                    $want=if($width -ge $v[2]){"producer$swap"}else{'hold'}
                    if($ans -cne $want){throw "$name $($v[0]) $width $swap"}
                    if((Measure-Matching198 $keys $prod $false) -ne 'hold'){throw 'incomplete'}
                    if((Measure-Matching198 $keys @($prod[0]) $true) -ne 'hold'){throw 'missing'}
                }
                $collision=$perms[0] -ceq $perms[1]
                if($collision -ne ($width -lt $v[2])){throw 'observation collision'}
                [pscustomobject]@{case=$name;scenario=$v[0];fields=$width;identical=$collision;straight=$answers[0];swapped=$answers[1]}
            }
        }
    }
}
if($rows.Count -ne 60 -or ($rows.case|Sort-Object -Unique).Count -ne 5){throw 'coverage'}
$rows
