# Evidence only. All rows are synthetic, window W1, LU-A connection generation 3.
# The closed issue/packet sets and 1:1 rule are premises, not derived from counts.
$ErrorActionPreference='Stop'
$parent='P/8/91'
$children=@('C1','C2')
$issued=@(
    @{p=$parent;c='C1';id='S/4/101';range='[0,4096)'}
    @{p=$parent;c='C2';id='S/4/102';range='[4096,8192)'}
)
$bindings=@(
    @{id='S/4/101';n='N/9/8'}
    @{id='S/4/102';n='N/9/7'}
)
# Equal statuses and lengths. Notification order is deliberately reversed.
$packets=@(
    @{n='N/9/7';status='ok';bytes=4096}
    @{n='N/9/8';status='ok';bytes=4096}
)
$lower=@(
    @{n='N/9/8';status='ok';bytes=4096}
    @{n='N/9/7';status='ok';bytes=4096}
)
$processed=@(
    @{id='S/4/101';c='C1';producerReturned=$true}
    @{id='S/4/102';c='C2';producerReturned=$true}
)
$parentEvents=foreach($kind in 'decision','returned','accepted','retired'){
    @{p=$parent;kind=$kind;children=$children;status='ok';bytes=8192}
}
function Test-ParentReturn203($events){
    foreach($kind in 'decision','returned','accepted','retired'){
        $one=@($events|Where-Object {$_.kind -ceq $kind})
        if($one.Count -ne 1 -or $one[0].p -cne $parent -or
           ($one[0].children -join '/') -cne 'C1/C2' -or
           $one[0].status -cne 'ok' -or $one[0].bytes -ne 8192){return $false}
    }
    return $true
}
# 209: one issuance per child. The independent dispatch roster is mandatory.
# A separate closed origin manifest is synthetic, not reconstructed from either
# visible roster. Failure to establish its independence must yield no witness.
function Test-ExactSet209($left,$right) {
    if(!$left.Count -or $left.Count -ne $right.Count){return $false}
    foreach($v in $left){
        if(!$v -or @($left|Where-Object {$_ -ceq $v}).Count -ne 1 -or
           @($right|Where-Object {$_ -ceq $v}).Count -ne 1){return $false}
    }
    return $true
}
function Resolve-All209($declared,$dispatch,$witness,$issuedRows,$verified) {
    if(!$dispatch -or !$dispatch.independent -or $dispatch.window -cne 'W1' -or
        $dispatch.parent -cne $parent){return 'hold_no_dispatch'}
    $actual=@($dispatch.rows)
    if(!(Test-ExactSet209 $declared $actual.c)){return 'hold_roster_mismatch'}
    if(!$witness -or !$witness.closed -or !$witness.independent -or
       $witness.window -cne $dispatch.window -or $witness.parent -cne $dispatch.parent){
        return 'hold_no_closure'
    }
    $tuples=@($actual|ForEach-Object {"$($_.c):$($_.id)"})
    if(!(Test-ExactSet209 $witness.keys $tuples)){return 'hold_manifest_mismatch'}
    $local=@($issuedRows|Where-Object p -CEQ $parent|ForEach-Object {"$($_.c):$($_.id)"})
    if(!(Test-ExactSet209 $local $tuples) -or !(Test-ExactSet209 $actual.id $actual.id)){
        return 'hold_issue_mismatch'
    }
    foreach($childId in $declared){
        if($verified[$childId] -cne 'confirmed'){return 'hold_terminal'}
    }
    return 'confirmed'
}
$base=$issued
$baseLinks=$bindings
$basePackets=$packets
$cases=[ordered]@{
  complete='confirmed'
  unlisted_child='hold_roster_mismatch'
  shared_loss='hold_manifest_mismatch'
  unknown_closure='hold_no_closure'
  missing_dispatch='hold_no_dispatch'
}
foreach($case in $cases.Keys){
    $issued=$base
    $bindings=$baseLinks
    $packets=$basePackets
    $dispatch=@{parent='P/8/91';window='W1';independent=$true;rows=@(
        @{c='C2';id='S/4/102'}
        @{c='C1';id='S/4/101'}
    )}
    $witness=@{parent='P/8/91';window='W1';closed=$true;independent=$true;
        keys=@('C1:S/4/101','C2:S/4/102')}
    if($case -in 'unlisted_child','shared_loss'){$witness.keys+='C3:S/4/103'}
    if($case -eq 'unlisted_child'){
        $dispatch.rows+=@{c='C3';id='S/4/103'}
        $issued+=@{p=$parent;c='C3';id='S/4/103';range='[0,4096)'}
        $bindings+=@{id='S/4/103';n='N/9/9'}
        $packets+=@{n='N/9/9';status='ok';bytes=4096}
    }
    if($case -eq 'unknown_closure'){$witness=$null}
    if($case -eq 'missing_dispatch'){$dispatch=$null}
    # 203 lines 40-62 unchanged for per-child and parent observations.
    $links=@($bindings|Where-Object {$case -ne 'missing_C2_binding' -or $_.id -ne 'S/4/102'})
    $terms=@($lower|Where-Object {$case -ne 'missing_C2_terminal' -or $_.n -ne 'N/9/7'})
    $left=@($packets|Where-Object {$links.n -cnotcontains $_.n})
    $unbound=@($issued|Where-Object {$links.id -cnotcontains $_.id})
    $state=@{}
    foreach($child in $children){
        $i=@($issued|Where-Object {$_.p -ceq $parent -and $_.c -ceq $child})
        if($i.Count -ne 1){throw 'issue population'}
        $b=@($links|Where-Object {$_.id -ceq $i[0].id})
        if(!$b.Count){
            # Uniqueness under the stated premises does not create direct evidence.
            $state[$child]=if($unbound.Count -eq 1 -and $left.Count -eq 1){'inference_only'}else{'unbound'}
            continue
        }
        if($b.Count -ne 1 -or @($links|Where-Object {$_.n -ceq $b[0].n}).Count -ne 1){throw 'binding collision'}
        $n=@($packets|Where-Object {$_.n -ceq $b[0].n})
        $t=@($terms|Where-Object {$_.n -ceq $b[0].n})
        $p=@($processed|Where-Object {$_.id -ceq $i[0].id -and $_.c -ceq $child -and $_.producerReturned})
        $state[$child]=if($n.Count -eq 1 -and $t.Count -eq 1 -and $p.Count -eq 1 -and
            $t[0].status -ceq $n[0].status -and $t[0].bytes -eq $n[0].bytes){'confirmed'}else{'terminal_unconfirmed'}
    }
    $all=$state.Count -eq $children.Count -and @($state.Values|Where-Object {$_ -ne 'confirmed'}).Count -eq 0
    $returned=Test-ParentReturn203 $parentEvents
    $verdict=Resolve-All209 $parentEvents[0].children $dispatch $witness $issued $state
    if(!$all -or !$returned -or $state.C1 -cne 'confirmed' -or $state.C2 -cne 'confirmed' -or
        $verdict -cne $cases[$case]){throw "unexpected $case $verdict"}
    [pscustomobject]@{case=$case;C1=$state.C1;C2=$state.C2;parent_return=$returned;
        declared=$children.Count;dispatch_count=if($dispatch){$dispatch.rows.Count}else{'unknown'};
        manifest_count=if($witness){$witness.keys.Count}else{'unknown'};legacy_all=$all;all_children=$verdict}
}
