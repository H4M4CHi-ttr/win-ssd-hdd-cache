# Synthetic collector streams only. No I/O identities or clock assumptions.
# Every transition is independently sequenced in source domain W1.
# A trusted handoff stamps the last old cut and new zero cut atomically
# against that source. The new collector's first possible row is 1.
# The old segment prefix and the final endpoint are fixed complete here.
$ErrorActionPreference='Stop'
function Test-Sequence212([int[]]$numbers,[int]$first) {
    foreach($n in $numbers){if($n -ne $first){return $false};$first++}
    return $true
}
function Resolve-Join212($view){
    if(!$view.oldEpoch -or !$view.newEpoch -or $view.oldEpoch -eq $view.newEpoch){return 'hold_epoch'}
    $b=$view.bridge
    if(!$b){return 'hold_no_handoff'}
    if(!$b.independent -or $b.scope -cne 'W1' -or $b.old -cne $view.oldEpoch -or
       $b.new -cne $view.newEpoch -or $b.oldLast -ne $view.left[-1] -or $b.newBase -ne 0){
        return 'hold_binding'
    }
    if(!(Test-Sequence212 $view.left 1) -or !(Test-Sequence212 $view.right ($b.newBase+1))){
        return 'hold_local_gap'
    }
    if($b.oldSourceEnd -ne $b.newSourceStart){return 'hold_source_gap'}
    return 'continuous_in_fixture'
}
$expected=@{
    hidden_reset='hold_epoch';epoch_only='hold_no_handoff';clean='continuous_in_fixture'
    missing_prefix='hold_local_gap';blind_interval='hold_source_gap'
}
$rows=foreach($case in 'hidden_reset','epoch_only','clean','missing_prefix','blind_interval'){
    $seal=@{scope='W1';old='E7';new='E8';oldLast=2;newBase=0;oldSourceEnd=102;newSourceStart=102;independent=$true}
    $v=@{left=@(1,2);right=@(1,2);oldEpoch='E7';newEpoch='E8';bridge=$seal}
    # Only the oracle knows the source events missing from the visible rows.
    $lost=0
    switch($case){
        'hidden_reset' {$v.oldEpoch=$null;$v.newEpoch=$null;$v.bridge=$null;$v.right=@(3,4);$lost=2}
        'epoch_only' {$v.bridge=$null}
        'missing_prefix' {$v.right=@(3,4);$lost=2}
        'blind_interval' {$seal.newSourceStart=104;$lost=2}
    }
    $flat=Test-Sequence212 ($v.left+$v.right) 1
    $local=(Test-Sequence212 $v.left 1) -and (Test-Sequence212 $v.right 1)
    $answer=Resolve-Join212 $v
    if($answer -cne $expected[$case] -or ($lost -and $answer -eq 'continuous_in_fixture')){throw $case}
    [pscustomobject]@{case=$case;old=$v.oldEpoch;new=$v.newEpoch;visible=($v.left+$v.right -join ',');
        flat_contiguous=$flat;segments_from_one=$local;handoff=[bool]$v.bridge;
        source_end=$v.bridge.oldSourceEnd;source_start=$v.bridge.newSourceStart;
        oracle_lost=$lost;verdict=$answer}
}
if(!$rows[0].flat_contiguous -or $rows[0].visible -cne $rows[3].visible -or
   $rows[2].visible -cne $rows[4].visible -or !$rows[4].segments_from_one){throw 'counterexample'}
$rows
