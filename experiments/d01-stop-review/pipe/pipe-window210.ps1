# Synthetic single parent incarnation. Positions in this list are not timestamps.
# Source enumerates every issue/terminal in the cut. Boundary inventories are
# exact, independent inputs for the same scope; an empty list is not missing.
$ErrorActionPreference='Stop'
function Get-WindowVerdict210($rows,$start,$end) {
    $lineComplete=($rows.Count -eq 2 -and ($rows -join ',') -ceq 'issue:A,terminal:A')
    if(!$lineComplete){throw 'unexpected in-window data'}
    $haveBounds=($null -ne $start -and $null -ne $end)
    $active=[Collections.Generic.HashSet[string]]::new()
    $population=[Collections.Generic.HashSet[string]]::new()
    if($haveBounds){
        foreach($id in $start.ids){
            if(!$active.Add($id)){throw 'duplicate start'}
            [void]$population.Add($id)
        }
    }
    foreach($line in $rows){
        $event,$key=$line.Split(':')
        if($event -ceq 'issue'){
            if(!$active.Add($key) -or !$population.Add($key)){throw 'reused child'}
        }elseif(!$active.Remove($key)){throw 'unexpected terminal'}
    }
    if(!$haveBounds){return @('unproven','hold','unknown')}
    if(!$active.SetEquals([string[]]$end.ids)){throw 'boundary mismatch'}
    $decision=if($active.Count -eq 0){'all_terminal'}else{'outstanding'}
    return @('verified_in_fixture',$decision,$population.Count)
}
$results=foreach($span in $false,$true){
    $history=@('open','issue:A','terminal:A','close')
    if($span){$history=@('issue:B')+$history+@('terminal:B')}
    $lo=[array]::IndexOf($history,'open')
    $hi=[array]::IndexOf($history,'close')
    $rows=$history[($lo+1)..($hi-1)]
    $atStart=@{ids=@()};$atEnd=@{ids=@()}
    if($span){$atStart.ids=@('B');$atEnd.ids=@('B')}
    foreach($mode in 'rows_only','both_bounds'){
        $start=$null;$end=$null
        if($mode -eq 'both_bounds'){$start=$atStart;$end=$atEnd}
        $scope,$decision,$population=Get-WindowVerdict210 $rows $start $end
        $expected=if($mode -eq 'rows_only'){'hold'}elseif($span){'outstanding'}else{'all_terminal'}
        if($decision -cne $expected){throw 'incorrect closure'}
        if($mode -eq 'both_bounds' -and $population -ne (1+[int]$span)){throw 'population mismatch'}
        $naive=($rows[0].Split(':')[1] -ceq $rows[1].Split(':')[1])
        [pscustomobject]@{oracle_history=$history -join ' ';evidence=$mode;rows=$rows -join ' ';
            start=if(!$start){'unknown'}elseif($start.ids.Count){$start.ids[0]}else{'empty'};
            end=if(!$end){'unknown'}elseif($end.ids.Count){$end.ids[0]}else{'empty'};
            rows_complete=$true;population=$population;scope=$scope;decision=$decision;
            rows_only_false_positive=($mode -eq 'rows_only' -and $naive -and $span)}
    }
}
if($results.Count -ne 4 -or ($results.rows|Sort-Object -Unique).Count -ne 1 -or
    @($results|Where-Object rows_only_false_positive).Count -ne 1){throw 'paired control'}
$results
