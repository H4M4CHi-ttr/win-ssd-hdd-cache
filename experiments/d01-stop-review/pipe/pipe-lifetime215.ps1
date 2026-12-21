# Logical events only. No OS buffers, pointers or live I/O. One delayed
# child, one write, a closed synthetic observation through child retirement.
$ErrorActionPreference='Stop'
$prior=@(Import-Csv -LiteralPath (Join-Path $PSScriptRoot '../results/pipe-layout213.csv') |
    Where-Object case -eq 'by_offset')
if($prior.Count -ne 1 -or $prior[0].layout -cne 'match' -or $prior[0].bound -cne 'True'){throw '213 input'}
function Resolve-Touch215($parent,$event,$mapping,$closed){
    if($event.parent -cne $parent.id -or $event.child -cne $parent.child -or
       $event.tick -le $parent.returnTick -or !$mapping.ContainsKey($event.destination)){return 'hold'}
    $target=$mapping[$event.destination]
    if($target -ceq $parent.storage -and $event.lo -lt $parent.hi -and $event.hi -gt $parent.lo){
        return 'post_return_write'
    }
    if(!$closed){return 'hold'}
    return 'no_overlap_in_fixture'
}
$parent=@{id='P/8/91';child='late/8/3';returnTick=2;storage='out/17';lo=0;hi=8192}
$event=@{parent=$parent.id;child=$parent.child;tick=3;destination='child_view';lo=0;hi=1;value=42}
$rows=foreach($actual in 'child/12','out/17'){
    # Same pre-return data and terminal order. Only the backing identity changes.
    $model=@{'child/12'=42;'out/17'=42}
    $before=$model[$parent.storage]
    $model[$actual]=$event.value
    $after=$model[$parent.storage]
    $binding=@{child_view=$actual}
    $v=Resolve-Touch215 $parent $event $binding $true
    $withoutBinding=Resolve-Touch215 $parent $event @{} $true
    $expected=if($actual -ceq 'out/17'){'post_return_write'}else{'no_overlap_in_fixture'}
    if($v -cne $expected -or $before -ne $after -or $withoutBinding -cne 'hold'){throw 'witness'}
    [pscustomobject]@{backing=$actual;pre_layout=$prior[0].layout;order='return>child_write>child_retire';
        changed_bytes=0;with_binding=$v;without_binding=$withoutBinding}
}
$rows
