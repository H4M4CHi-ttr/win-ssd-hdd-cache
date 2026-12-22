# Synthetic write attribution after legitimate reuse. No addresses or real I/O.
# Assume independently collected writer identity, ownership ledger and ordered
# handoff for this one event. The writer's lifetime is not the slot's lifetime.
$ErrorActionPreference='Stop'
function Resolve-Owner216($event,$source,$ledger,$boundary){
    if(!$source -or !$ledger -or !$boundary){return 'hold'}
    if($source.event -cne $event.id -or $boundary.event -cne $event.id -or
       $ledger.slot -cne $event.slot -or $boundary.slot -cne $event.slot -or
       $ledger.transfer -cne $boundary.transfer -or $event.lo -lt $ledger.lo -or
       $event.hi -gt $ledger.hi -or $event.lo -ge $event.hi){return 'hold'}
    if(!($boundary.parentReturn -lt $boundary.handoff -and
         $boundary.handoff -lt $boundary.write -and $boundary.write -lt $boundary.end)){return 'hold'}
    if($ledger.current -le $ledger.previous){return 'hold'}
    if($source.writer -ceq $ledger.authorized -and $source.grant -eq $ledger.current){return 'new_owner_write'}
    if($source.writer -ceq $ledger.oldChild -and $source.grant -eq $ledger.previous){return 'late_old_child_write'}
    return 'hold'
}
$event=@{id='W1';slot='out/17';lo=0;hi=1;before=42;after=42}
$ledger=@{slot='out/17';lo=0;hi=8192;transfer='T1';previous=8;current=9;
          authorized='owner/new';oldChild='late/8/3'}
$boundary=@{event='W1';slot='out/17';transfer='T1';parentReturn=2;handoff=3;write=4;end=5}
$rows=foreach($old in $false,$true){
    $source=if($old){@{event='W1';writer='late/8/3';grant=8}}else{@{event='W1';writer='owner/new';grant=9}}
    $want=if($old){'late_old_child_write'}else{'new_owner_write'}
    $full=Resolve-Owner216 $event $source $ledger $boundary
    $noSource=Resolve-Owner216 $event $null $ledger $boundary
    $noLedger=Resolve-Owner216 $event $source $null $boundary
    $noCut=Resolve-Owner216 $event $source $ledger $null
    if($full -cne $want -or $noSource -ne 'hold' -or $noLedger -ne 'hold' -or $noCut -ne 'hold'){throw 'attribution'}
    [pscustomobject]@{slot=$event.slot;range='[0,1)';before=$event.before;after=$event.after;
        writer=$source.writer;grant=$source.grant;current=$ledger.current;decision=$full;
        missing_writer=$noSource;missing_ownership=$noLedger;missing_handoff=$noCut}
}
if(@($rows|Group-Object slot,range,before,after).Count -ne 1 -or $rows[0].decision -eq $rows[1].decision){throw 'paired control'}
$rows
