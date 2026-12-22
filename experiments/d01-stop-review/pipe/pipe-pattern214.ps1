# Synthetic bytes in memory. The pre-return sample is checked against the
# immutable source, independently of the order used to assemble the output.
$ErrorActionPreference='Stop'
$snapshot='LU-A/3/S1'
$parent='P/8/91'
$source=[byte[]]::new(8192)
for($i=0;$i -lt 4096;$i++){
    $source[$i]=($i*17+3)%128
    $source[4096+$i]=$source[$i] # 214: identical blocks, no change to checker
}
$issued=@{'S/4/101'=0;'S/4/102'=4096}
$finished=foreach($id in 'S/4/102','S/4/101'){
    $data=[byte[]]::new(4096)
    [Array]::Copy($source,$issued[$id],$data,0,4096)
    [pscustomobject]@{issue=$id;parent=$parent;snapshot=$snapshot;bytes=$data}
}
function Test-Layout213($children,$links,$sample,$expected){
    $seen=@{}
    $badChild=0
    foreach($c in $children){
        if(!$issued.ContainsKey($c.issue) -or $seen.ContainsKey($c.issue) -or $c.parent -cne $parent -or
           $c.snapshot -cne $snapshot -or $c.bytes.Length -ne 4096){throw 'invalid child fixture'}
        $seen[$c.issue]=$true
        $base=$issued[$c.issue]
        for($i=0;$i -lt 4096;$i++){if($c.bytes[$i] -ne $expected[$base+$i]){$badChild++}}
    }
    if($seen.Count -ne 2 -or $sample.bytes.Length -ne 8192){throw 'incomplete fixture'}
    $badParent=0
    $first=-1
    for($i=0;$i -lt 8192;$i++){
        if($sample.bytes[$i] -ne $expected[$i]){
            if($first -lt 0){$first=$i}
            $badParent++
        }
    }
    # Only independent sample-to-request evidence can attribute the byte comparison.
    $binding=@($links|Where-Object {$_.capture -ceq $sample.capture})
    $bound=$binding.Count -eq 1 -and $binding[0].parent -ceq $parent -and
        $binding[0].snapshot -ceq $snapshot -and $binding[0].phase -ceq 'before_return'
    $decision=if(!$bound){'hold'}elseif($badChild -or $badParent){'mismatch'}else{'match'}
    [pscustomobject]@{child_mismatches=$badChild;sample_mismatches=$badParent;first_difference=$first;bound=$bound;decision=$decision}
}
# Only the equal-halves variant executes. Distinct-halves numbers are saved 213 data.
$prior=Join-Path $PSScriptRoot '../results/pipe-layout213.csv'

$stored=Import-Csv -LiteralPath $prior
if(@($stored).Count -ne 3){throw "213 input"}
foreach($layout in 'by_offset','by_arrival'){
    $output=[byte[]]::new(8192)
    $cursor=0
    $placed=foreach($c in $finished){
        $dest=if($layout -eq 'by_arrival'){$cursor}else{$issued[$c.issue]}
        [Array]::Copy($c.bytes,0,$output,$dest,$c.bytes.Length)
        $cursor+=$c.bytes.Length
        "$($issued[$c.issue])>$dest"
    }
    $path=$placed -join '|'
    $swapped=$path -ceq '4096>0|0>4096'
    if(!$swapped -and $path -cne '4096>4096|0>0'){throw 'layout path'}
    if($swapped -ne ($layout -eq 'by_arrival')){throw 'swap not exercised'}
    $links=@(@{capture='R/17';parent=$parent;snapshot=$snapshot;phase='before_return'})
    $v=Test-Layout213 $finished $links @{capture='R/17';bytes=$output} $source
    if(!$v.bound -or $v.child_mismatches -or $v.sample_mismatches -or $v.decision -ne 'match'){throw 'same halves'}
    $r=@($stored|Where-Object case -eq $layout)
    $want=if($swapped){8192}else{0}
    if($r.Count -ne 1 -or $r[0].bound -ne 'True' -or $r[0].completion_offsets -ne '4096/0' -or
        [int]$r[0].child_mismatches -ne 0 -or [int]$r[0].sample_mismatches -ne $want){throw '213 control'}
    [pscustomobject]@{layout=$layout;source_to_destination=$path;swapped=$swapped;equal214_mismatches=$v.sample_mismatches;distinct213_saved_mismatches=$r[0].sample_mismatches}
}
