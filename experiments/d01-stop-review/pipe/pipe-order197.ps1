# Public review uses generated expectations, not captured bytes.
# Offline diagnostic only. No replay of the gate. A local link is not D01 acceptance.
$ErrorActionPreference='Stop'
function Measure-PipePair197([string[]]$Rows) {
    $packet=@(); $producer=@()
    for($i=0;$i -lt $Rows.Count;$i++){
        # Optional identifiers exist only in synthetic controls.
        if($Rows[$i] -cmatch '^packet ([0-9]+) ([0-9]+)(?: key=([0-9]+/[0-9]+/[0-9]+))?$'){
            $packet+=@{line=$i;key=$Matches[3];status=$Matches[1];bytes=$Matches[2]}
        }elseif($Rows[$i] -cmatch '^producer(?: key=([0-9]+/[0-9]+/[0-9]+))?$'){
            $producer+=@{line=$i;key=$Matches[1]}
        }
    }
    if($producer.Count -ne 1 -or $packet.Count -ne 1){return 'no_unique_pair'}
    $order=if($packet[0].line -lt $producer[0].line){'packet_first'}else{'producer_first'}
    $link=if(!$packet[0].key -or !$producer[0].key){'missing_id'}elseif($packet[0].key -cne $producer[0].key){'mismatch'}else{'linked'}
    return "$order/$($packet[0].status)/$($packet[0].bytes)/$link"
}
$expected=@{
    withdraw='no_unique_pair'
    'packet-first'='packet_first/0/4096/missing_id'
    'producer-first'='producer_first/0/4096/missing_id'
    cancel='producer_first/995/0/missing_id'
    warm='producer_first/0/4096/missing_id'
    'late-cancel'='packet_first/0/4096/missing_id'
}
$observed=@{}
foreach($file in 'source_owner.txt','late_source.txt'){
    $lines=Get-Content -LiteralPath (Join-Path $PSScriptRoot "../target/public-inputs/$file")
    $starts=@(for($i=0;$i -lt $lines.Count;$i++){if($lines[$i] -cmatch '^case '){$i}})
    $starts+=$lines.Count
    for($j=0;$j -lt $starts.Count-1;$j++){
        $a=$starts[$j];$b=$starts[$j+1]-1
        $name=$lines[$a].Substring(5)
        $rows=$lines[($a+1)..$b]
        $v=Measure-PipePair197 $rows
        if($observed.ContainsKey($name) -or $v -cne $expected[$name]){throw "fixture $name"}
        $observed[$name]=$v
        $events=@($rows|Where-Object {$_ -cmatch '^(packet |producer$)'})
        $noise=@($rows -replace '^probe .*','probe 1 0 0 0' -replace '^(cancel-request|not-found 1168)$','not-found 0')
        foreach($variant in @('events','noise')){
            $inputRows=if($variant -eq 'events'){$events}else{$noise}
            if((Measure-PipePair197 $inputRows) -cne $v){throw "projection $name"}
        }
        foreach($kind in 'packet','producer'){
            $subset=@($rows|Where-Object {$_ -cnotmatch "^$kind( |$)"})
            if((Measure-PipePair197 $subset) -ne 'no_unique_pair'){throw "missing $kind"}
        }
        "$file $($a+1)-$($b+1) $name $v"
    }
}
if($observed.Count -ne 6 -or $observed['packet-first'] -ne $observed['late-cancel'] -or $observed['producer-first'] -ne $observed['warm']){throw 'collision'}
# Two incompatible assignments give exactly the same untagged sequence.
$tags=@('1/9/8','1/9/7','1/10/8','2/9/8')
foreach($tag in $tags){
    $pair=@('packet 0 4096 key=1/9/8',"producer key=$tag")
    $want=if($tag -eq $tags[0]){'linked'}else{'mismatch'}
    if((Measure-PipePair197 $pair) -ne "packet_first/0/4096/$want"){throw 'tag'}
    if((Measure-PipePair197 ($pair -replace ' key=.*','')) -ne $observed['late-cancel']){throw 'projection'}
    if((Measure-PipePair197 ($pair+$pair[0])) -ne 'no_unique_pair'){throw 'duplicate'}
}
'PASS: 6 generated schedules, 12 projection controls, 12 missing-event controls, 4 synthetic keys with erasure and duplicate checks. No D01 verdict.'
