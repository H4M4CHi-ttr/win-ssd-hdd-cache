# Synthetic text only. No PnP calls or elevation.
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
. (Join-Path $PSScriptRoot 'read-lab-stack.ps1')

$id = 'SCSI\DISK&VEN_LAB\UNIT_TEST'
$probe = 'WinSsdHddCacheProbeP04'
$head = @(
    'Microsoft PnP ユーティリティ', '',
    "インスタンス ID:  $id", 'デバイスの説明:  fixture', 'クラス名:  DiskDrive',
    'クラス GUID: {4d36e967-e325-11ce-bfc1-08002be10318}',
    '製造元の名前:  test', '状態:  開始', 'ドライバー名:  disk.inf',
    '拡張ドライバー名:  oem1.inf', 'サービス:  disk'
)
$old = $head + @('スタック:    partmgr', "      $probe", '      disk', '      iScsiPrt')
$new = $head + @("スタック:    \Driver\$probe", '      \Driver\PartMgr', '      \Driver\disk', '      \Driver\iScsiPrt')
$tail = @('一致するドライバー:', '    ドライバー名: disk.inf', "    inf:  Declarative Filters = $probe")
$passed = 0
function Assert-Order([string[]]$Rows, [string]$Expected) {
    $output = @(Get-P04LabStackOrder -Lines $Rows -InstanceId $id)
    if ($output.Count -ne 1 -or $output[0] -cne $Expected) { throw 'wrong relative order' }
    $script:passed++
}
function Assert-Held([string[]]$Rows) {
    try { $null = Get-P04LabStackOrder -Lines $Rows -InstanceId $id }
    catch {
        if ($_.Exception.Message -cne 'P04_STACK_INCONCLUSIVE') { throw 'non-static failure' }
        $script:passed++
        return
    }
    throw 'ambiguous evidence accepted'
}
Assert-Order $old 'partmgr-first'
Assert-Order ($old + $tail) 'partmgr-first'
Assert-Order $new 'probe-first'
Assert-Order ($new + $tail) 'probe-first'
Assert-Order @($new | ForEach-Object { $_.Trim() } | Where-Object { $_ }) 'probe-first'
Assert-Order ($head[0..9] + $old[11..14]) 'partmgr-first'
Assert-Held ($old + $new)
Assert-Held ($old + $tail + $old)
Assert-Held ($old + @('rogue'))
Assert-Held ($old + @('スタック: partmgr'))
Assert-Held ($old + $tail + @('スタック: partmgr'))
Assert-Held ($head + @('スタック: partmgr', 'disk', 'iScsiPrt') + $tail)
Assert-Held ($head + @("スタック: $probe", $probe, 'disk', 'iScsiPrt'))
Assert-Held ($head + @('スタック: partmgr', 'disk', $probe, 'iScsiPrt'))
Assert-Held ($head + @('スタック: partmgr', $probe, 'other', 'disk', 'iScsiPrt'))
Assert-Held ($head + @('スタック: partmgr', $probe, 'disk'))
foreach ($item in @(
    @{At=2; Text="インスタンス ID: $id-extra"},
    @{At=4; Text='クラス名: other'},
    @{At=5; Text='クラス GUID: {00000000-0000-0000-0000-000000000000}'},
    @{At=7; Text='状態: 停止'},
    @{At=8; Text='ドライバー名: other.inf'},
    @{At=10; Text='サービス: other'},
    @{At=11; Text='note: partmgr'},
    @{At=12; Text="disk,iScsiPrt"},
    @{At=13; Text=("di"+[char]0x200b+"sk")},
    @{At=12; Text="$probe-extra"},
    @{At=12; Text="other\$probe"}
)) {
    $copy = $old.Clone()
    $copy[$item.At] = $item.Text
    Assert-Held $copy
}
$binding = [pscustomobject]@{
    Selector=$id; OSId='SCSI\DISK&VEN_LAB\SYSTEM'; AllClassMatches=1; OSExcluded=$true
}
$sha = [Security.Cryptography.SHA256]::Create()
try {
    $digest = [BitConverter]::ToString($sha.ComputeHash([Text.Encoding]::Unicode.GetBytes($id+[char]0))).Replace('-','')
} finally { $sha.Dispose() }
$runtime = [pscustomobject]@{
    Attachment=$true
    Target=[pscustomobject]@{
        DiskNumber=1; OSNumber=0; Bytes=67108864; InstanceSHA256=$digest
        UpperPosition=$true; SystemDiskExcluded=$true
    }
}
function Assert-Placement([string[]]$Rows, [string]$Expected) {
    $got = @()
    try { $got = @(Assert-P04LabProbeFirst -Lines $Rows -Binding $binding -Runtime $runtime) }
    catch {
        if ($_.Exception.Message -cne $Expected -or $got.Count) { throw 'unexpected placement failure' }
        $script:passed++
        return
    }
    if ($Expected -cne 'P04_PROBE_FIRST_BOUND' -or $got.Count -ne 1 -or $got[0] -cne $Expected) {
        throw 'unbound placement accepted'
    }
    $script:passed++
}
Assert-Placement $old 'P04_POSITION_BELOW_PARTMGR'
Assert-Placement $new 'P04_PROBE_FIRST_BOUND'
Assert-Placement ($old+$new) 'P04_STACK_INCONCLUSIVE'
$knownBinding=$binding
$knownRuntime=$runtime
try {
    $binding=@($knownBinding)
    Assert-Placement $new 'P04_STACK_BINDING_INCONCLUSIVE'
    $binding=$knownBinding
    $runtime=@($knownRuntime)
    Assert-Placement $new 'P04_STACK_BINDING_INCONCLUSIVE'
    $runtime=[pscustomobject]@{ Attachment=$true; Target=@($knownRuntime.Target) }
    Assert-Placement $new 'P04_STACK_BINDING_INCONCLUSIVE'
    $runtime=[pscustomobject]@{ Attachment=$true; Target=[pscustomobject]@{ DiskNumber=1 } }
    Assert-Placement $new 'P04_STACK_BINDING_INCONCLUSIVE'
} finally {
    $runtime=$knownRuntime
    $binding=$knownBinding
}
foreach ($bad in @(
    @($binding,'OSId',$id.ToLowerInvariant()), @($binding,'OSId',''),
    @($binding,'OSExcluded','False'), @($binding,'AllClassMatches',2),
    @($binding,'AllClassMatches','1'), @($runtime,'Attachment',$false),
    @($runtime.Target,'DiskNumber',0), @($runtime.Target,'OSNumber',-1),
    @($runtime.Target,'DiskNumber','1'), @($runtime.Target,'Bytes',67108865),
    @($runtime.Target,'UpperPosition',$false), @($runtime.Target,'SystemDiskExcluded','true'),
    @($runtime.Target,'InstanceSHA256',('A'*64)), @($runtime.Target,'InstanceSHA256',$null)
)) {
    $item,$key,$wrong=$bad
    $saved=$item.$key
    try { $item.$key=$wrong; Assert-Placement $new 'P04_STACK_BINDING_INCONCLUSIVE' }
    finally { $item.$key=$saved }
}
Write-Output "P04_STACK_ORDER_PASS cases=$passed"
