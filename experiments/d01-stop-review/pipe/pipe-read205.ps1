# Synthetic W1, LU-A generation 3. One parent-relative READ [0,8192).
# A transfer row independently describes the actual span, not the requested
# length or a prefix inferred from the status. Source population is closed.
$ErrorActionPreference='Stop'
$parent='P/8/91'
$limit=8192
$children=@('C1','C2')
$parentEvents=foreach($kind in 'decision','returned','accepted','retired'){
    @{id=$parent;kind=$kind;children=$children;status='ok';bytes=8192}
}
$links=@{'C1'='N/9/8';'C2'='N/9/7'}
$rows=foreach($case in 'duplicate_head','reverse_full','short_tail'){
    $second=if($case -eq 'duplicate_head'){0}else{4096}
    $length=if($case -eq 'short_tail'){2048}else{4096}
    $request=@{C1=0;C2=$second}
    $transfers=@(
        [pscustomobject]@{child='C2';start=$second;end=$second+$length}
        [pscustomobject]@{child='C1';start=0;end=4096}
    )
    $terminal=@(
        @{n='N/9/7';status='ok';bytes=$length}
        @{n='N/9/8';status='ok';bytes=4096}
    )
    $processed=@('C1','C2')
    $report=$parentEvents[1].bytes
    foreach($kind in 'decision','returned','accepted','retired'){
        $one=@($parentEvents|Where-Object {$_.kind -ceq $kind -and $_.id -ceq $parent})
        if($one.Count -ne 1 -or $one[0].bytes -ne $report -or $one[0].status -ne 'ok' -or
            ($one[0].children -join '/') -cne 'C1/C2'){throw 'parent observation'}
    }
    $ended=0
    $sum=0
    foreach($id in $children){
        $t=@($terminal|Where-Object {$_.n -ceq $links[$id]})
        if($t.Count -ne 1 -or $t[0].status -ne 'ok' -or $processed -cnotcontains $id){throw 'child terminal'}
        $ended++
        $sum+=$t[0].bytes
        $x=@($transfers|Where-Object child -eq $id)
        if($x.Count -ne 1 -or $x[0].start -lt $request[$id] -or $x[0].end -gt ($request[$id]+4096) -or
            ($x[0].end-$x[0].start) -ne $t[0].bytes){throw 'span evidence'}
    }
    $cursor=0
    $covered=0
    $holes=@()
    foreach($x in ($transfers|Sort-Object start)){
        if($x.start -gt $cursor){$holes+="[$cursor,$($x.start))"}
        $covered+=[Math]::Max(0,$x.end-[Math]::Max($cursor,$x.start))
        $cursor=[Math]::Max($cursor,$x.end)
    }
    if($cursor -lt $limit){$holes+="[$cursor,$limit)"}
    $gap=$holes -join '|'
    $full=$holes.Count -eq 0 -and $covered -eq $limit
    $actual="$sum/$covered/$gap"
    $expected=@{duplicate_head='8192/4096/[4096,8192)';reverse_full='8192/8192/';short_tail='6144/6144/[6144,8192)'}
    if($actual -cne $expected[$case] -or $ended -ne 2 -or $report -ne 8192 -or
       $full -ne ($case -eq 'reverse_full')){throw "$case $actual"}
    [pscustomobject]@{case=$case;parent_reported=$report;parent_return_seen=$true;children_ended=$ended;child_bytes=$sum;sum_matches=($sum -eq $report);unique_bytes=$covered;missing=$gap;full_range=$full}
}
$rows
