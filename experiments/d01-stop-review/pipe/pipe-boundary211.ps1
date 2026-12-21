# Synthetic positions only. S/E are exact snapshots at their own cuts.
# O/C open/close the log. The verdict concerns C, not E.
# Assumed independent complete issue/terminal sequencer for the same scope:
# every transition advances once, no reset, atomic snapshot and boundary stamps.
# Optional bridge rows are independently retained transitions outside O..C.
$ErrorActionPreference='Stop'
function Resolve-Boundary211($start,$end,$log,$cuts,$bridge) {
    if($null -eq $cuts){return 'hold_unaligned'}
    $live=[Collections.Generic.HashSet[string]]::new()
    foreach($id in $start){[void]$live.Add($id)}
    $cursor=$cuts.S
    foreach($phase in 'O','C','E'){
        $part=if($phase -eq 'C'){$log}else{$bridge[$phase]}
        foreach($r in $part){
            if($r.seq -ne ($cursor+1) -or $r.seq -gt $cuts[$phase]){return 'hold_gap'}
            $cursor=$r.seq
            if($r.op -eq 'issue'){$ok=$live.Add($r.id)}
            else{$ok=$live.Remove($r.id)}
            if(!$ok){throw 'fixture transition'}
        }
        if($cursor -ne $cuts[$phase]){return 'hold_gap'}
        if($phase -eq 'C'){$atClose=@($live)}
    }
    if(!$live.SetEquals([string[]]$end)){throw 'end mismatch'}
    if($atClose.Count){return 'outstanding_'+($atClose -join '+')}
    return 'all_terminal'
}
$results=foreach($extra in $false,$true){
    $path=if($extra){'S b O a A C B E'}else{'S O a A C E'}
    $active=[Collections.Generic.HashSet[string]]::new()
    $cuts=@{};$events=@();$seq=0
    foreach($step in $path.Split(' ')){
        if($step -cin 'S','O','C','E'){
            $cuts[$step]=$seq
            if($step -eq 'S'){$start=@($active)}
            if($step -eq 'C'){$oracle=@($active)}
            if($step -eq 'E'){$end=@($active)}
            continue
        }
        $id=$step.ToUpperInvariant()
        if($step -ceq $id){$op='terminal';$ok=$active.Remove($id)}
        else{$op='issue';$ok=$active.Add($id)}
        if(!$ok){throw 'oracle transition'}
        $events+=@{seq=++$seq;op=$op;id=$id}
    }
    $log=@($events|Where-Object {$_.seq -gt $cuts.O -and $_.seq -le $cuts.C})
    $visible=($log|ForEach-Object {"$($_.op)-$($_.id)"}) -join ' '
    if($start.Count -or $end.Count -or $visible -cne 'issue-A terminal-A'){throw 'different view'}
    foreach($mode in 'unlinked','stamps','bridge'){
        if(!$extra -and $mode -eq 'bridge'){continue}
        $stamps=if($mode -ne 'unlinked'){$cuts}else{$null}
        $rows=@{O=@();E=@()}
        if($mode -eq 'bridge'){
            $rows.O=@($events|Where-Object {$_.seq -le $cuts.O})
            $rows.E=@($events|Where-Object {$_.seq -gt $cuts.C})
        }
        $v=Resolve-Boundary211 $start $end $log $stamps $rows
        $expected=if($mode -eq 'unlinked'){'hold_unaligned'}elseif(!$extra){'all_terminal'}
            elseif($mode -eq 'stamps'){'hold_gap'}else{'outstanding_B'}
        if($v -cne $expected -or $oracle.Count -ne [int]$extra){throw "$path $mode $v"}
        [pscustomobject]@{history=$path;mode=$mode;lists='empty/empty';log=$visible;
            stamps_SOCE=if($stamps){@($cuts.S,$cuts.O,$cuts.C,$cuts.E) -join '/'}else{'unknown'};
            at_close_oracle=if($oracle.Count){'B'}else{'empty'};decision=$v}
    }
}
$results
