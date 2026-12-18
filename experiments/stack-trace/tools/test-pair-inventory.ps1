# Only synthetic values. The collection functions are never called.
$ErrorActionPreference='Stop'
$source=Join-Path $PSScriptRoot 'read-pair-inventory.ps1'

function Confirm-Result([bool]$ok,[string]$label) {
    if (!$ok) {throw "pair inventory fixture failed ($label)"}
}
$tokens=$null;$parserErrors=$null
$tree=[Management.Automation.Language.Parser]::ParseFile($source,[ref]$tokens,[ref]$parserErrors)
Confirm-Result (!$parserErrors.Count -and !@($tree.EndBlock.Statements|Where-Object {
    $_ -isnot [Management.Automation.Language.FunctionDefinitionAst]
}).Count) 'definitions only'
$commands=@($tree.FindAll({param($v)$v -is [Management.Automation.Language.CommandAst]},$true))
foreach($call in $commands) {
    $name=$call.GetCommandName()
    Confirm-Result ($name -in 'Select-Object','Sort-Object','Where-Object','ForEach-Object','ConvertTo-Json',
        'Resolve-D01PairInventory','Get-D01InventoryView','Get-D01RecheckedDisk','Get-D01ParentEvidence',
        'Get-D01CounterHolds','Test-D01PrivateReaders','Confirm-D01InventoryDirectory',
        'Get-CimInstance','Get-Disk','Get-Partition','Get-PhysicalDisk','Get-PnpDevice','Get-PnpDeviceProperty',
        'Get-StoragePool','Get-BitLockerVolume','Get-StorageReliabilityCounter','Get-ItemProperty','Get-Item',
        'Get-Acl','Get-FileHash','Join-Path') 'review every command and exclude native helpers'
}

# Load only the three in-memory predicates. No collection or export
# function is defined in the test runspace, even on the Windows CI host.
foreach($required in 'Resolve-D01PairInventory','Get-D01CounterHolds','Test-D01PrivateReaders'){
    $one=@($tree.EndBlock.Statements | Where-Object Name -ceq $required)
    Confirm-Result ($one.Count -eq 1) 'exactly one predicate'
    foreach($call in $one[0].FindAll({param($n)$n -is [Management.Automation.Language.CommandAst]},$true)){
        Confirm-Result ($call.GetCommandName() -in 'Select-Object','Sort-Object','Where-Object','ForEach-Object') 'pure predicate'
    }
    . ([scriptblock]::Create($one[0].Extent.Text))
}
function New-TestView {
    $h=[pscustomobject]@{Number=2;Model='ST3500413AS';SerialNumber='H001';UniqueId='uid-h';BusType='SATA';Size=[long]500107862016;FirmwareVersion='test-a';
        IsBoot=$false;IsSystem=$false;BootFromDisk=$false;IsClustered=$false;LogicalSectorSize=512;PhysicalSectorSize=512;Path='link-h';Guid='disk-h'}
    $s=[pscustomobject]@{Number=3;Model='SK hynix BC501 HFM128GDJTNG-8310A';SerialNumber='S001';UniqueId='uid-s';BusType='NVMe';Size=[long]128035676160;FirmwareVersion='test-b';
        IsBoot=$false;IsSystem=$false;BootFromDisk=$false;IsClustered=$false;LogicalSectorSize=512;PhysicalSectorSize=4096;Path='link-s';Guid=$null}
    $o=[pscustomobject]@{Number=0;Model='OS';SerialNumber='OS99';UniqueId='uid-o';IsBoot=$true;IsSystem=$true;BootFromDisk=$true;Path='link-o';Guid='disk-o'}
    $all=@($o,$h,$s)
    foreach($item in $all){$item|Add-Member -NotePropertyName NumberOfPartitions -NotePropertyValue 1}
    $p=@(foreach($d in $all){[pscustomobject]@{DiskNumber=$d.Number;PartitionNumber=1;Offset=16777216;Size=100663296;IsBoot=$d.IsBoot;IsSystem=$d.IsSystem;GptType='data';Guid=('p'+$d.Number)}})
    $dd=@(foreach($d in $all){[pscustomobject]@{Index=$d.Number;Model=$d.Model;SerialNumber=$d.SerialNumber;PNPDeviceID=('TEST\STORAGE\'+$d.Number)}})
    $pd=@(foreach($d in $all){[pscustomobject]@{SerialNumber=$d.SerialNumber;UniqueId=$d.UniqueId;BusType=$d.BusType;Size=$d.Size;DeviceId=80+$d.Number}})
    [pscustomobject]@{Boot='test-boot';SystemDisk=0;Disks=$all;Partitions=$p;Drives=$dd;Physical=$pd}
}
function Get-TestPair($s) { Resolve-D01PairInventory -View $s -HddSerial 'H001' -SsdSerial 'S001' }

$fixture=New-TestView
$good=Get-TestPair $fixture
Confirm-Result ($good.Linked -and !$good.Qualified -and $good.Origin -eq 2 -and $good.Cache -eq 3) 'full join'
# DiskNumber is an in-boot join key only. Never use Get-PhysicalDisk.DeviceId as Number.
$renumber=New-TestView
$renumber.Disks[1].Number=8;$renumber.Drives[1].Index=8;$renumber.Partitions[1].DiskNumber=8
Confirm-Result ((Get-TestPair $renumber).Origin -eq 8) 'renumber'
foreach($fault in 'wrong-label','near-model','bridge','raid','boot','system','boot-part','unknown','overlap','duplicate-serial','clone','pnp','physical','swap','geometry','gone','fw','partition-guid','os-map'){
    $v=New-TestView
    switch($fault){
        'wrong-label' {$v.Disks[1].SerialNumber='unrelated'}
        'near-model'  {$v.Disks[2].Model='HFM128GDJTNG-8310AX'}
        'bridge'      {$v.Disks[1].BusType='USB'}
        'raid'        {$v.Disks[2].BusType='RAID'}
        'boot'        {$v.Disks[2].IsBoot=$true}
        'system'      {$v.Disks[1].IsSystem=$true}
        'boot-part'   {$v.Partitions[2].IsSystem=$true}
        'unknown'     {$v.Disks[2].IsBoot=$null}
        'overlap'     {$v.Disks[2].Number=2}
        'duplicate-serial' {$v.Disks[0].SerialNumber='H001'}
        'clone'       {$v.Disks[0].UniqueId='uid-h'}
        'pnp'         {$v.Drives[1].PNPDeviceID=$v.Drives[0].PNPDeviceID}
        'physical'    {$v.Physical[2].UniqueId='not-the-ssd'}
        'swap'        {$v.Drives[2].Index=2;$v.Drives[1].Index=3}
        'geometry'    {$v.Disks[1].PhysicalSectorSize=0}
        'gone'        {$v.Drives=@($v.Drives[0],$v.Drives[1])}
        'fw'          {$v.Disks[1].FirmwareVersion=''}
        'partition-guid' {$v.Partitions[2].Guid=$v.Partitions[1].Guid}
        'os-map'      {$v.SystemDisk=2}
    }
    $answer=Get-TestPair $v
    Confirm-Result (!$answer.Linked -and !$answer.Qualified -and $null -eq $answer.Origin -and $null -eq $answer.Cache -and $answer.Holds.Count -gt 0) $fault
    Confirm-Result (($answer|ConvertTo-Json -Compress) -notmatch 'S001|H001|uid-|link-|TEST\\') 'no private ID on hold'
}
Confirm-Result (!(Resolve-D01PairInventory $fixture 'H001' 'H001').Linked) 'same label'
Confirm-Result (!(Resolve-D01PairInventory $fixture ' ' 'S001').Linked) 'blank label'
'PAIR_INVENTORY_SYNTHETIC_ONLY identifier joins, ambiguity, OS exclusion and holds verified. No qualification.'

# These are triage reasons, never evidence of successful qualification.
$healthy=[pscustomobject]@{DeviceId='3';Temperature=31;TemperatureMax=70;ReadErrorsUncorrected=0;
    WriteErrorsUncorrected=0;PowerOnHours=14;Wear=4}
Confirm-Result (@(Get-D01CounterHolds $healthy 3 'Cache').Count -eq 0) 'present basic counters'
Confirm-Result (@(Get-D01CounterHolds $healthy 2 'Cache').Count -gt 0) 'unrelated counter'
foreach($case in 'Temperature','ReadErrorsUncorrected','WriteErrorsUncorrected','PowerOnHours','Wear'){
    $missing=$healthy.PSObject.Copy()
    $missing.$case=$null
    Confirm-Result (@(Get-D01CounterHolds $missing 3 'Cache').Count -gt 0) "missing $case"
}
foreach($issue in 'Temperature','Wear','ReadErrorsUncorrected','WriteErrorsUncorrected'){
    $bad=$healthy.PSObject.Copy()
    $bad.$issue=100
    Confirm-Result (@(Get-D01CounterHolds $bad 3 'Cache').Count -gt 0) "counter warning $issue"
}
'PAIR_TRIAGE_SYNTHETIC_ONLY missing counters, wrong device and health warnings held.'

function New-SampleAccessRule([string]$value) {
    [pscustomobject]@{IdentityReference=[pscustomobject]@{Value=$value};AccessControlType='Allow'}
}
$self='S-1-5-21-100-200-300-1000'
$local=@((New-SampleAccessRule $self),(New-SampleAccessRule 'S-1-5-18'),(New-SampleAccessRule 'S-1-5-32-544'))
Confirm-Result (Test-D01PrivateReaders $self $self $local) 'private owner'
Confirm-Result (!(Test-D01PrivateReaders 'S-1-5-18' $self $local)) 'unexpected owner'
Confirm-Result (!(Test-D01PrivateReaders $self $self @())) 'missing permissions'
Confirm-Result (!(Test-D01PrivateReaders $self $self ($local+@(New-SampleAccessRule 'S-1-1-0')))) 'world access'
Confirm-Result (!(Test-D01PrivateReaders $self $self ($local+@(New-SampleAccessRule 'S-1-5-32-545')))) 'other users'
'PAIR_SCOPE_SYNTHETIC_ONLY private ACL, no commands at import, no native command-line identifiers.'
