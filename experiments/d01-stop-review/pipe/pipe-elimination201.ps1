# Diagnostic only. Reuse the four one_missing fixtures, leaving their verdicts intact.
# Both namespaces are distinct. Only A's link is visible. No ordering heuristic.
$ErrorActionPreference='Stop'
function Resolve-Residual201($view,[bool]$closed,[bool]$bijection) {
    if(!$closed -or !$bijection){return 'hold'}
    $left=@($view.sends | Where-Object {$_ -cne $view.boundSend})
    $right=@($view.notices | Where-Object {$_ -cne $view.boundNotice})
    if($view.sends.Count -ne 2 -or $view.notices.Count -ne 2 -or
       $left.Count -ne 1 -or $right.Count -ne 1){return 'hold'}
    return $left[0]+'->'+$right[0]
}
$fixtures=@(Import-Csv -LiteralPath (Join-Path $PSScriptRoot '../results/pipe-binding200.csv') |
    Where-Object {$_.mode -ceq 'one_missing'})
if($fixtures.Count -ne 4){throw 'unexpected source coverage'}
$rows=foreach($f in $fixtures){
    if($f.decision -cne 'missing' -or $f.held -cne 'True'){throw 'prior changed'}
    # Reconstruct the surviving link from the fixture generator (200), not the answer column.
    $s=@('S4/31/1','S4/31/2')
    $n=@($f.observed.Split('|') | ForEach-Object {'N'+$_})
    $a=$s[0];$b=$s[1];$c='S4/31/3'
    $x=@('N4/31/1','N4/31/2')[[int]$f.crossed]
    $y=@('N4/31/2','N4/31/1')[[int]$f.crossed]
    $z='N4/31/3'
    $view=@{sends=$s;notices=$n;boundSend=$a;boundNotice=$x}
    $blind=Resolve-Residual201 $view $true $true
    if($blind -cne "$b->$y"){throw 'not a unique residual'}
    foreach($world in 'closed','outside','fanout','unproved'){
        # Hidden truth is used only by the oracle. Outside retains global 1:1;
        # fanout has a complete window but B produced no notification in it.
        $truth=switch($world){
            'outside' {"$a->$x";"$c->$y";"$b->$z"}
            'fanout' {"$a->$x";"$a->$y"}
            default {"$a->$x";"$b->$y"}
        }
        $closed=$world -in 'closed','fanout'
        $bijection=$world -in 'closed','outside'
        $decision=Resolve-Residual201 $view $closed $bijection
        $wrong=$truth -cnotcontains $blind
        if($wrong -ne ($world -in 'outside','fanout')){throw 'fault control'}
        if(($decision -cne 'hold') -ne ($world -eq 'closed')){throw 'scope'}
        if($decision -cne 'hold' -and $truth -cnotcontains $decision){throw 'misattribution'}
        [pscustomobject]@{crossed=$f.crossed;arrival=$f.arrival;world=$world;observed=$f.observed;known="$a->$x";closed_proven=$closed;one_to_one_proven=$bijection;blind=$blind;blind_wrong=$wrong;decision=$decision;oracle=($truth -join '|')}
    }
}
if($rows.Count -ne 16){throw 'coverage'}
$rows
