# Offline synthetic two-issue window. Local triples are namespaced by side.
# Each candidate set is an independent issue-time constraint, not an observation
# of arrival order. All constraints must hold. A closed 1:1 window is assumed.
$ErrorActionPreference='Stop'
function Resolve-PipeBinding200($sends,$notices,$records) {
    if(!$records.Count){return 'missing'}
    if($sends.Count -ne 2 -or $notices.Count -ne 2 -or
       $sends[0] -ceq $sends[1] -or $notices[0] -ceq $notices[1]){return 'invalid'}
    foreach($key in $sends){
        if(!@($records | Where-Object {$_.send -ceq $key}).Count){return 'missing'}
    }
    $solutions=@()
    foreach($i in 0,1){
        $assignment=@{}
        $assignment[$sends[0]]=$notices[$i]
        $assignment[$sends[1]]=$notices[1-$i]
        $ok=$true
        foreach($r in $records){
            if(!$assignment.ContainsKey($r.send) -or $r.candidates -cnotcontains $assignment[$r.send]){$ok=$false;break}
        }
        if($ok){$solutions+=($assignment[$sends[0]]+'|'+$assignment[$sends[1]])}
    }
    if($solutions.Count -eq 0){return 'contradiction'}
    if($solutions.Count -gt 1){return 'ambiguous'}
    return $solutions[0]
}

$send=@('4/31/1','4/31/2')
$rows=foreach($cross in 0,1){
    # The oracle is used only to build fixtures and score the two matchers.
    $truth=@($send[$cross],$send[1-$cross])
    $oracle=$truth -join '|'
    foreach($arrival in 0,1){
        $notices=@($send[$arrival],$send[1-$arrival])
        $numeric=foreach($s in $send){$notices|Where-Object {$_ -ceq $s}}
        $blindWrong=($numeric -join '|') -cne $oracle
        if($blindWrong -ne ($cross -eq 1)){throw 'numeric control'}
        foreach($mode in 'unique','none','multiple','conflict','one_missing','collision'){
            $records=@()
            for($j=0;$j -lt 2;$j++){
                if($mode -eq 'none' -or ($mode -eq 'one_missing' -and $j -eq 1)){continue}
                $candidates=switch($mode){
                    'multiple' {$send}
                    'collision' {$truth[0]}
                    default {$truth[$j]}
                }
                $records+=@{send=$send[$j];candidates=@($candidates)}
            }
            if($mode -eq 'conflict'){
                $records+=@{send=$send[0];candidates=@($truth[1])}
            }
            $out=Resolve-PipeBinding200 $send $notices $records
            $expect=switch($mode){
                'unique' {$oracle}
                'multiple' {'ambiguous'}
                'none' {'missing'}
                'one_missing' {'missing'}
                default {'contradiction'}
            }
            if($out -cne $expect){throw "$mode $cross $arrival $out"}
            [array]::Reverse($records)
            if((Resolve-PipeBinding200 $send $notices $records) -cne $out){throw 'record order dependence'}
            [pscustomobject]@{crossed=$cross;arrival=$arrival;mode=$mode;observed=($notices -join '|');oracle=$oracle;numeric=($numeric -join '|');numeric_wrong=$blindWrong;decision=$out;held=($mode -ne 'unique')}
        }
    }
}
foreach($arrival in 0,1){
    $pair=@($rows|Where-Object {$_.mode -eq 'none' -and $_.arrival -eq $arrival})
    if($pair.Count -ne 2 -or $pair[0].observed -cne $pair[1].observed -or $pair[0].oracle -ceq $pair[1].oracle){throw 'indistinguishable pair'}
}
if($rows.Count -ne 24){throw 'coverage'}
$rows
