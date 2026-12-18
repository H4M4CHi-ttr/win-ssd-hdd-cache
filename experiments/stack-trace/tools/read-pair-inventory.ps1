# D01 #115. Definitions only. No collection on load or from repository tests.
# Metadata is private. A link is not a target grant or a safety decision.
function Resolve-D01PairInventory {
    param($View,[string]$HddSerial,[string]$SsdSerial)
    $reasons=[Collections.Generic.List[string]]::new()
    $links=@{}
    $system=@($View.Disks | Where-Object { $null -ne $_.Number -and $_.Number -eq $View.SystemDisk })
    if (!$View.Boot -or $null -eq $View.SystemDisk -or $system.Count -ne 1 -or
        $system[0].IsBoot -isnot [bool] -or !$system[0].IsBoot) { $reasons.Add('unknown-os') }
    if ($HddSerial.Trim() -ieq $SsdSerial.Trim()) { $reasons.Add('same-label') }
    foreach($role in 'Origin','Cache') {
        $label=if($role -eq 'Origin'){$HddSerial}else{$SsdSerial}
        $model=if($role -eq 'Origin'){'^(?:Seagate )?ST3500413AS(?: ATA Device)?\z'}
               else{'^(?:(?:SK hynix )?(?:BC501 )?)HFM128GDJTNG-8310A(?: NVMe)?\z'}
        $bus=if($role -eq 'Origin'){'SATA'}else{'NVMe'}
        if([string]::IsNullOrWhiteSpace($label) -or $label -notmatch '^[!-~]{2,128}\z' -or
           $label -match '^(?:0+|F+|UNKNOWN|NONE|N/A|DEFAULT|SERIALNUMBER)\z'){
            $reasons.Add("$role-label");continue
        }
        # Count collisions case-insensitively; require an exact label after
        # removing only field padding. Do not rewrite byte order or punctuation.
        $dd=@($View.Drives | Where-Object { ([string]$_.SerialNumber).Trim(' ') -ieq $label })
        $disk=@($View.Disks | Where-Object { ([string]$_.SerialNumber).Trim(' ') -ieq $label })
        $pd=@($View.Physical | Where-Object { ([string]$_.SerialNumber).Trim(' ') -ieq $label })
        if($dd.Count -ne 1 -or $disk.Count -ne 1 -or $pd.Count -ne 1){
            $reasons.Add("$role-missing-or-ambiguous");continue
        }
        $d=$disk[0];$w=$dd[0];$physical=$pd[0]
        foreach($entry in $d,$w,$physical){
            if(![string]::Equals(([string]$entry.SerialNumber).Trim(' '),$label,[StringComparison]::Ordinal)){
                $reasons.Add("$role-label-mismatch")
            }
        }
        if(([string]$d.Model).Trim(' ') -notmatch $model -or ([string]$w.Model).Trim(' ') -notmatch $model -or
           [string]$d.BusType -ine $bus -or [string]$physical.BusType -ine $bus){
            $reasons.Add("$role-model-or-bus")
        }
        $id=([string]$d.UniqueId).Trim(' ')
        if(!$id -or $id -match '^(0+|F+|UNKNOWN|NONE|N/A)\z' -or $id -ine ([string]$physical.UniqueId).Trim(' ') -or
            @($View.Disks|Where-Object {([string]$_.UniqueId).Trim(' ') -ieq $id}).Count -ne 1 -or
            @($View.Physical|Where-Object {([string]$_.UniqueId).Trim(' ') -ieq $id}).Count -ne 1){
            $reasons.Add("$role-unique-id")
        }
        if(!$w.PNPDeviceID -or !$d.Path -or $null -eq $d.Number -or $null -eq $w.Index -or $w.Index -ne $d.Number -or
            @($View.Drives|Where-Object PNPDeviceID -eq $w.PNPDeviceID).Count -ne 1 -or
            @($View.Drives|Where-Object Index -eq $w.Index).Count -ne 1 -or
            @($View.Disks|Where-Object Number -eq $d.Number).Count -ne 1 -or
            @($View.Disks|Where-Object Path -eq $d.Path).Count -ne 1){
            $reasons.Add("$role-path")
        }
        if($d.Guid -and @($View.Disks|Where-Object Guid -eq $d.Guid).Count -ne 1){$reasons.Add("$role-disk-guid")}
        if($d.Number -eq $View.SystemDisk){$reasons.Add("$role-os")}
        foreach($flag in 'IsBoot','IsSystem','BootFromDisk','IsClustered'){
            if($d.$flag -isnot [bool] -or $d.$flag){$reasons.Add("$role-$flag")}
        }
        if(!$d.FirmwareVersion -or $d.LogicalSectorSize -notin 512,4096 -or $d.PhysicalSectorSize -notin 512,4096 -or
            $d.PhysicalSectorSize -lt $d.LogicalSectorSize -or !$d.Size -or $physical.Size -ne $d.Size -or
            ($role -eq 'Origin' -and $d.Size -ne 500107862016) -or
            ($role -eq 'Cache' -and ($d.Size -lt 128000000000 -or $d.Size -ge 129000000000))){
            $reasons.Add("$role-firmware-or-geometry")
        }
        $parts=@($View.Partitions|Where-Object DiskNumber -eq $d.Number|Sort-Object Offset)
        if($null -eq $d.NumberOfPartitions -or $parts.Count -ne $d.NumberOfPartitions){$reasons.Add("$role-partition-count")}
        $limit=0
        foreach($part in $parts){
            if($part.IsBoot -isnot [bool] -or $part.IsBoot -or $part.IsSystem -isnot [bool] -or $part.IsSystem -or
               ([string]$part.GptType).Trim('{}') -in 'c12a7328-f81f-11d2-ba4b-00a0c93ec93b','de94bba4-06d1-4d40-a16a-bfd50179d6ac' -or
               $part.MbrType -in 0x27,0xef,0x42){
                $reasons.Add("$role-special-partition")
            }
            if($part.Guid -and @($View.Partitions|Where-Object Guid -eq $part.Guid).Count -ne 1){$reasons.Add("$role-partition-guid")}
            if($null -eq $part.Offset -or !$part.Size -or $part.Offset -lt $limit -or $part.Size -gt $d.Size -or
               $part.Offset -gt ($d.Size-$part.Size)){$reasons.Add("$role-overlap-or-range");continue}
            $limit=$part.Offset+$part.Size
        }
        $links[$role]=$d.Number
    }
    $linked=$reasons.Count -eq 0 -and $links.Count -eq 2
    [pscustomobject]@{Linked=$linked;Qualified=$false;Holds=@($reasons.ToArray())
        Origin=if($linked){$links.Origin};Cache=if($linked){$links.Cache}}
}

function Get-D01CounterHolds($Counter,$Number,[string]$Role) {
    if($null -eq $Counter -or [string]$Counter.DeviceId -cne [string]$Number) {
        "$Role-counter-binding"
        return
    }
    foreach($key in 'Temperature','ReadErrorsUncorrected','WriteErrorsUncorrected','PowerOnHours'){
        if($null -eq $Counter.$key){"$Role-missing-$key"}
    }
    if($Counter.ReadErrorsUncorrected -gt 0 -or $Counter.WriteErrorsUncorrected -gt 0){"$Role-uncorrected"}
    if($null -ne $Counter.Temperature -and ($Counter.Temperature -le 0 -or
       ($Counter.TemperatureMax -gt 0 -and $Counter.Temperature -ge $Counter.TemperatureMax))){"$Role-temperature-review"}
    if($Role -eq 'Cache' -and $null -eq $Counter.Wear){"$Role-missing-Wear"}
    if($Counter.Wear -ge 100){"$Role-wear-review"}
}

# Snapshot the host view. Never carry a disk number over to another sample.
function Get-D01InventoryView {
    $os=Get-CimInstance -ClassName Win32_OperatingSystem
    $raw=@(Get-Disk | Sort-Object Number)
    $partitions=@(Get-Partition | Sort-Object DiskNumber,Offset | Select-Object DiskNumber,PartitionNumber,Offset,Size,Guid,
        GptType,MbrType,Type,IsActive,IsBoot,IsSystem,IsOffline,IsReadOnly,IsHidden,IsShadowCopy,DriveLetter,AccessPaths)
    $boot=@($partitions | Where-Object { $_.DriveLetter -and ([string]$_.DriveLetter+':') -ieq $os.SystemDrive })
    $v=[pscustomobject][ordered]@{
        Boot=$os.LastBootUpTime.ToUniversalTime().ToString('o')
        OS=$os.Caption
        Build=$os.BuildNumber
        Architecture=$os.OSArchitecture
        Revision=(Get-ItemProperty -LiteralPath 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion' -Name UBR).UBR
        SystemDisk=$(if($boot.Count -eq 1){$boot[0].DiskNumber})
        Disks=@($raw|Select-Object Number,Model,SerialNumber,FirmwareVersion,UniqueId,UniqueIdFormat,Path,Location,Guid,Signature,
            PartitionStyle,NumberOfPartitions,Size,PhysicalSectorSize,LogicalSectorSize,IsOffline,IsReadOnly,IsSystem,IsBoot,BootFromDisk,
            IsClustered,@{n='BusType';e={[string]$_.BusType}},@{n='Health';e={[string]$_.HealthStatus}},@{n='Status';e={$_.OperationalStatus -join ','}})
        Partitions=$partitions
        Drives=@(Get-CimInstance -ClassName Win32_DiskDrive|Sort-Object Index|Select-Object Index,Model,FirmwareRevision,SerialNumber,
            PNPDeviceID,SCSIPort,SCSIBus,SCSITargetId,SCSILogicalUnit)
        Physical=@(Get-PhysicalDisk|Sort-Object UniqueId,DeviceId|Select-Object DeviceId,SerialNumber,Model,UniqueId,UniqueIdFormat,
            FirmwareVersion,Size,PhysicalLocation,PhysicalSectorSize,LogicalSectorSize,Usage,CanPool,
            @{n='BusType';e={[string]$_.BusType}},@{n='Media';e={[string]$_.MediaType}},@{n='Health';e={[string]$_.HealthStatus}})
    }
    [pscustomobject]@{View=$v;RawDisks=$raw}
}

# Do not pass an instance ID to a native process command line.
# A path or reported stack is not evidence of request delivery.
function Get-D01ParentEvidence([string]$Instance) {
    $seen=@{}
    for($level=0;$level -lt 16;$level++){
        if(!$Instance -or $Instance -cnotmatch '^[A-Za-z0-9_ .&()+#-]+\\[A-Za-z0-9_ .&()+#\\{}-]+\z' -or
            $Instance.Length -gt 199 -or $seen.ContainsKey($Instance)){throw 'ambiguous-pnp-chain'}
        $seen[$Instance]=$true
        $node=@(Get-PnpDevice -PresentOnly -InstanceId $Instance)
        if($node.Count -ne 1 -or $node[0].InstanceId -ine $Instance -or $node[0].Status -ne 'OK'){throw 'missing-present-node'}
        $props=@(Get-PnpDeviceProperty -InstanceId $Instance | Where-Object {
            $_.KeyName -match '^DEVPKEY_Device_(Parent|LocationPaths|LocationInfo|Service|DriverInfPath|DriverProvider|DriverVersion|UpperFilters|LowerFilters|Stack|Children|HardwareIds|CompatibleIds|ProblemCode)$|^DEVPKEY_PciDevice_(Current|Max)Link(Speed|Width)$'
        }|Sort-Object KeyName|Select-Object KeyName,Type,Data)
        [pscustomobject]@{Instance=$Instance;Class=$node[0].Class;Status=$node[0].Status;Properties=$props}
        $parent=@($props|Where-Object KeyName -eq 'DEVPKEY_Device_Parent')
        if($parent.Count -ne 1 -or !$parent[0].Data){throw 'missing-parent'}
        $Instance=[string]$parent[0].Data
        if($Instance -ieq 'HTREE\ROOT\0'){return}
    }
    throw 'pnp-depth'
}

function Get-D01RecheckedDisk($Initial,[string]$Hdd,[string]$Ssd,[string]$Role) {
    $now=Get-D01InventoryView
    $pair=Resolve-D01PairInventory $now.View $Hdd $Ssd
    if(!$pair.Linked -or ($Initial|ConvertTo-Json -Depth 10 -Compress) -cne ($now.View|ConvertTo-Json -Depth 10 -Compress)){
        throw 'view-changed'
    }
    $bound=@($now.RawDisks | Where-Object Number -eq $pair.$Role)
    if($bound.Count -ne 1){throw 'no unique disk object'}
    $bound[0]
}

function Test-D01PrivateReaders([string]$Owner,[string]$Self,$Rules) {
    if(!$Self -or $Self -cne $Owner -or !$Rules){return $false}
    $own=$false
    foreach($rule in $Rules){
        if([string]$rule.AccessControlType -eq 'Deny'){continue}
        $sid=$rule.IdentityReference.Value
        if([string]$rule.AccessControlType -ne 'Allow' -or $sid -notin $Self,'S-1-5-18','S-1-5-32-544'){return $false}
        if($sid -eq $Self){$own=$true}
    }
    $own
}
function Confirm-D01InventoryDirectory($Folder) {
    for($parent=$Folder;$parent;$parent=$parent.Parent){
        if($parent.Attributes -band [IO.FileAttributes]::ReparsePoint){throw 'Linked path'}
    }
    $acl=Get-Acl -LiteralPath $Folder.FullName
    $owner=$acl.GetOwner([Security.Principal.SecurityIdentifier]).Value
    $self=[Security.Principal.WindowsIdentity]::GetCurrent().User.Value
    $rules=$acl.GetAccessRules($true,$true,[Security.Principal.SecurityIdentifier])
    if(!(Test-D01PrivateReaders $owner $self $rules)){throw 'Unverified private output ACL'}
}

# A separate owner decision is required before collection. Run from a
# trusted fresh Windows PowerShell session, with no transcript or redirection.
# Write only a new report inside a pre-existing private local directory.
function Export-D01PairInventory {
    [CmdletBinding()]
    param([Parameter(Mandatory)][ValidateSet('Reference','Pair')][string]$Stage,
          [Parameter(Mandatory)][string]$Directory,[switch]$ReadOnlySurvey,
          [string]$HddSerial,[string]$SsdSerial)
    if(!$ReadOnlySurvey){throw 'No collection requested'}
    if($Stage -eq 'Pair' -and (!$HddSerial -or !$SsdSerial)){throw 'Both physical labels are required'}
    $ErrorActionPreference='Stop'
    $WarningPreference='SilentlyContinue'
    $VerbosePreference='SilentlyContinue'
    if($Directory -notmatch '^[A-Za-z]:\\[^:]+$' -or $Directory.Substring(0,2) -ine $env:SystemDrive){throw 'Use the approved private OS directory'}
    $dest=Get-Item -LiteralPath $Directory -Force
    if(!$dest.PSIsContainer -or !$dest.Parent){throw 'Missing private directory'}
    Confirm-D01InventoryDirectory $dest
    $op=[guid]::NewGuid().ToString('N')
    $record=[ordered]@{Version=1;Sample=$op;Utc=[datetime]::UtcNow.ToString('o');Stage=$Stage;Qualified=$false;Complete=$false;TargetsBoundAtSamples=$false}
    $holds=[Collections.Generic.List[string]]::new()
    try{
        $first=Get-D01InventoryView
        $record.Before=$first.View
        $record.Board=@(Get-CimInstance -ClassName Win32_BaseBoard|Select-Object Manufacturer,Product,Version)
        $record.Bios=@(Get-CimInstance -ClassName Win32_BIOS|Select-Object Manufacturer,SMBIOSBIOSVersion,ReleaseDate)
        $record.PageFiles=@(Get-CimInstance -ClassName Win32_PageFileUsage|Select-Object Name)
        $record.PageSettings=@(Get-CimInstance -ClassName Win32_PageFileSetting|Select-Object Name)
        $record.Dump=Get-ItemProperty -LiteralPath 'HKLM:\SYSTEM\CurrentControlSet\Control\CrashControl' |
            Select-Object CrashDumpEnabled,DumpFile,MinidumpDir,DedicatedDumpFile
        $record.Volumes=@(Get-CimInstance -ClassName Win32_Volume|Select-Object DeviceID,DriveLetter,FileSystem,
            BlockSize,Capacity,SerialNumber,BootVolume,SystemVolume,PageFilePresent,DirtyBitSet)
        try{
            $record.Encryption=@(Get-BitLockerVolume|Select-Object MountPoint,VolumeType,VolumeStatus,EncryptionMethod,
                EncryptionPercentage,ProtectionStatus,LockStatus)
        }catch{$holds.Add('encryption-unavailable')}
        try{
            $record.PoolMembers=@(foreach($pool in @(Get-StoragePool -IsPrimordial $false)){
                Get-PhysicalDisk -StoragePool $pool | Select-Object DeviceId,UniqueId,SerialNumber
            })
        }catch{$holds.Add('pool-inventory-incomplete')}
        if($Stage -eq 'Pair'){
            $pair=Resolve-D01PairInventory $first.View $HddSerial $SsdSerial
            $record.Links=$pair
            foreach($reason in $pair.Holds){$holds.Add($reason)}
            if($pair.Linked){
                $record.Targets=[ordered]@{}
                foreach($role in 'Origin','Cache'){
                    $number=$pair.$role
                    $dev=@($first.View.Drives | Where-Object Index -eq $number)
                    if($dev.Count -ne 1){throw 'binding-changed'}
                    try{$target=Get-D01RecheckedDisk $first.View $HddSerial $SsdSerial $role}
                    catch{$holds.Add('view-changed');break}
                    $item=[ordered]@{Number=$number;Utc=[datetime]::UtcNow.ToString('o')}
                    if([string]$target.HealthStatus -ne 'Healthy'){$holds.Add("$role-disk-health");break}
                    if(@($record.PoolMembers|Where-Object UniqueId -eq $target.UniqueId).Count){
                        $holds.Add("$role-pool-member")
                        break
                    }
                    $record.Targets[$role]=$item
                    $chain=[Collections.Generic.List[object]]::new()
                    try{Get-D01ParentEvidence $dev[0].PNPDeviceID | ForEach-Object {$chain.Add($_)}}
                    catch{$holds.Add("$role-pnp-incomplete");break}
                    finally{$item.Nodes=$chain.ToArray()}
                    if(!$chain.Count){$holds.Add("$role-pnp-incomplete");break}
                    if(!@($item.Nodes[0].Properties|Where-Object {$_.KeyName -eq 'DEVPKEY_Device_Stack' -and $_.Data}).Count){
                        $holds.Add("$role-stack-incomplete");break
                    }
                    try{$target=Get-D01RecheckedDisk $first.View $HddSerial $SsdSerial $role}
                    catch{$holds.Add('view-changed');break}
                    try{
                        $again=@(Get-D01ParentEvidence $dev[0].PNPDeviceID)
                        if(($again|ConvertTo-Json -Depth 10 -Compress) -cne ($item.Nodes|ConvertTo-Json -Depth 10 -Compress)){
                            throw 'topology changed'
                        }
                    }catch{$holds.Add("$role-pnp-incomplete");break}
                    try{
                        $health=@(Get-StorageReliabilityCounter -Disk $target | Select-Object DeviceId,Temperature,TemperatureMax,
                            Wear,PowerOnHours,ReadErrorsTotal,ReadErrorsCorrected,ReadErrorsUncorrected,WriteErrorsTotal,
                            WriteErrorsCorrected,WriteErrorsUncorrected,ReadLatencyMax,WriteLatencyMax,FlushLatencyMax,
                            StartStopCycleCount,LoadUnloadCycleCount)
                        if($health.Count -ne 1 -or [string]$health[0].DeviceId -cne [string]$number){throw 'counter-binding'}
                        $item.Reliability=$health[0]
                        foreach($reason in @(Get-D01CounterHolds $health[0] $number $role)){$holds.Add($reason)}
                    }catch{$holds.Add("$role-reliability-unavailable");break}
                }
                $record.RunningDrivers=@(Get-CimInstance -ClassName Win32_SystemDriver -Filter "State='Running'" |
                    Select-Object Name,PathName,State,StartMode)
            }
        }
        $record.After=(Get-D01InventoryView).View
        if(($record.Before|ConvertTo-Json -Depth 10 -Compress) -cne ($record.After|ConvertTo-Json -Depth 10 -Compress)){
            $holds.Add('view-changed')
        }
        if($Stage -eq 'Pair'){
            $record.TargetsBoundAtSamples=($pair.Linked -and !$holds.Count -and $record.Targets.Count -eq 2)
            if(!$record.TargetsBoundAtSamples){$record.Links=$null}
        }
        $record.Complete=$true
    }catch{$holds.Add('collection-interrupted');$record.Links=$null}
    $record.EndUtc=[datetime]::UtcNow.ToString('o')
    $record.Holds=@($holds|Sort-Object -Unique)
    Confirm-D01InventoryDirectory $dest
    $file=Join-Path $dest.FullName ("d01-115-$Stage-$op.json")
    $bytes=[Text.UTF8Encoding]::new($false).GetBytes(($record|ConvertTo-Json -Depth 16 -Compress))
    $raw=[IO.File]::Open($file,'CreateNew','Write','None')
    try{$raw.Write($bytes,0,$bytes.Length);$raw.Flush($true)}finally{$raw.Dispose()}
    $sha=[Security.Cryptography.SHA256]::Create()
    try{$digest=[BitConverter]::ToString($sha.ComputeHash($bytes)).Replace('-','')}finally{$sha.Dispose()}
    if((Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash -cne $digest){throw 'Inventory readback failed'}
    [pscustomobject]@{Sample=$op;Stage=$Stage;Complete=$record.Complete;Holds=$record.Holds;Qualified=$false;SHA256=$digest}
}
