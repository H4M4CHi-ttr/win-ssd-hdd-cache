# Synthetic bytes in memory. The pre-return sample is checked against the
# immutable source, independently of the order used to assemble the output.
$ErrorActionPreference='Stop'
$snapshot='LU-A/3/S1'
$parent='P/8/91'
$source=[byte[]]::new(8192)
for($i=0;$i -lt 4096;$i++){
    $source[$i]=($i*17+3)%128
    $source[4096+$i]=128+(($i*29+11)%128)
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
foreach($case in 'by_offset','by_arrival','unbound'){
    $output=[byte[]]::new(8192)
    $cursor=0
    foreach($c in $finished){
        $dest=if($case -eq 'by_arrival'){$cursor}else{$issued[$c.issue]}
        [Array]::Copy($c.bytes,0,$output,$dest,$c.bytes.Length)
        $cursor+=$c.bytes.Length
    }
    $sample=@{capture='R/17';bytes=$output.Clone()}
    $links=@()
    if($case -ne 'unbound'){$links+=@{capture='R/17';parent=$parent;snapshot=$snapshot;phase='before_return'}}
    $v=Test-Layout213 $finished $links $sample $source
    $expected=@{by_offset='match';by_arrival='mismatch';unbound='hold'}
    $count=if($case -eq 'by_arrival'){8192}else{0}
    if($v.child_mismatches -ne 0 -or $v.sample_mismatches -ne $count -or
       $v.decision -cne $expected[$case] -or $v.bound -ne ($case -ne 'unbound')){throw $case}
    [pscustomobject]@{case=$case;completion_offsets=($finished|ForEach-Object {$issued[$_.issue]}) -join '/';
        child_mismatches=$v.child_mismatches;sample_mismatches=$v.sample_mismatches;
        first_difference=$v.first_difference;bound=$v.bound;layout=$v.decision}
}
