# Offline reader for the recorded Japanese PnPUtil layout of the D01 iSCSI lab.
# Input must come from a successful, separately bound, single-instance query.
# Never print device identifiers. This function does not call PnPUtil.
function Get-P04LabStackOrder {
    param([string[]]$Lines, [string]$InstanceId)

    $hold = 'P04_STACK_INCONCLUSIVE'
    if (!$Lines -or $Lines.Count -gt 512 -or $InstanceId -cnotmatch '^[!-~]{1,199}\z' -or
        $InstanceId.Contains('?')) { throw $hold }
    $rows = @(foreach ($line in $Lines) {
        if ($null -eq $line -or $line.Length -gt 4096 -or
            $line -match '[\x00-\x08\x0a-\x1f\x7f\ufffd]') { throw $hold }
        if ($line.Trim()) { $line.Trim() }
    })
    if ($rows.Count -lt 12 -or $rows[0] -cne 'Microsoft PnP ユーティリティ' -or
        @($rows -cmatch '^インスタンス ID:').Count -ne 1 -or
        @($rows -cmatch '^スタック:').Count -ne 1) { throw $hold }

    # Keep the class, base driver and instance in the same device block.
    if ($rows[1] -cnotmatch '^インスタンス ID:\s*(.+)$' -or
        ![string]::Equals($Matches[1], $InstanceId, [StringComparison]::OrdinalIgnoreCase) -or
        $rows[2] -cnotmatch '^デバイスの説明:\s*\S' -or
        $rows[3] -cnotmatch '^クラス名:\s*DiskDrive$' -or
        $rows[4] -notmatch '^クラス GUID:\s*\{4d36e967-e325-11ce-bfc1-08002be10318\}$' -or
        $rows[5] -cnotmatch '^製造元の名前:\s*\S' -or
        $rows[6] -cnotmatch '^状態:\s*開始$' -or
        $rows[7] -notmatch '^ドライバー名:\s*disk\.inf$') { throw $hold }
    $at = 8
    if ($rows[$at] -match '^拡張ドライバー名:\s*oem[0-9]+\.inf$') { $at++ }
    if ($rows[$at] -match '^サービス:\s*disk$') { $at++ }

    # The first driver is on the label line. Later INF metadata is not a stack.
    if ($rows.Count -lt $at + 4 -or $rows[$at] -cnotmatch '^スタック:\s*(\S+)$') { throw $hold }
    $names = @($Matches[1]) + $rows[($at+1)..($at+3)]
    if ($rows.Count -gt $at + 4 -and $rows[$at+4] -cne '一致するドライバー:') { throw $hold }
    if (@($names -cnotmatch '^(?:\\[Dd][Rr][Ii][Vv][Ee][Rr]\\)?[a-zA-Z0-9]+$').Count) { throw $hold }
    $names = @($names -replace '^\\Driver\\', '')
    $order = $names -join ','
    if ($order -ieq 'partmgr,WinSsdHddCacheProbeP04,disk,iScsiPrt') { return 'partmgr-first' }
    if ($order -ieq 'WinSsdHddCacheProbeP04,partmgr,disk,iScsiPrt') { return 'probe-first' }
    throw $hold
}

# Placement experiment only. Both ordinary reader results are nonempty
# strings. Require one explicit order and the independently supplied binding.
function Assert-P04LabProbeFirst {
    [CmdletBinding()]
    param([string[]]$Lines, $Binding, $Runtime)

    $hold = 'P04_STACK_BINDING_INCONCLUSIVE'
    try {
        # PowerShell enumerates member access even on a one-element array.
        # A receipt is one parsed object, not a collection of possible rows.
        foreach ($obj in @($Binding,$Runtime,$Runtime.Target)) {
            if ($null -eq $obj -or ($obj -is [Collections.IEnumerable] -and
                $obj -isnot [Collections.IDictionary])) { throw $hold }
        }
        $target = $Runtime.Target
        $id = $Binding.Selector
        $os = $Binding.OSId
        foreach ($key in @($id,$os)) {
            if ($key -isnot [string] -or $key -cnotmatch '^[!-~]{1,199}\z' -or
                $key.Contains('?') -or $key -cnotmatch '^[^\\]+\\[^\\]+\\[^\\]+\z') { throw $hold }
        }
        if ([string]::Equals($id,$os,[StringComparison]::OrdinalIgnoreCase)) { throw $hold }
        foreach ($value in @($Binding.OSExcluded,$Runtime.Attachment,$target.UpperPosition,$target.SystemDiskExcluded)) {
            if ($value -isnot [bool] -or !$value) { throw $hold }
        }
        foreach ($value in @($Binding.AllClassMatches,$target.DiskNumber,$target.OSNumber,$target.Bytes)) {
            if (($value -isnot [int] -and $value -isnot [long]) -or $value -lt 0 -or
                $value -gt [int]::MaxValue) { throw $hold }
        }
        if ($Binding.AllClassMatches -ne 1 -or $target.DiskNumber -eq $target.OSNumber -or
            $target.Bytes -ne 67108864 -or $target.InstanceSHA256 -isnot [string]) { throw $hold }
        $sha = [Security.Cryptography.SHA256]::Create()
        try {
            $bytes = [Text.Encoding]::Unicode.GetBytes($id+[char]0)
            $digest = [BitConverter]::ToString($sha.ComputeHash($bytes)).Replace('-','')
        } finally { $sha.Dispose() }
        if (![string]::Equals($digest,$target.InstanceSHA256,[StringComparison]::Ordinal)) { throw $hold }
    } catch { throw 'P04_STACK_BINDING_INCONCLUSIVE' }
    $matchesOrder = @(Get-P04LabStackOrder -Lines $Lines -InstanceId $id)
    if ($matchesOrder.Count -ne 1 -or $matchesOrder[0] -cne 'probe-first') {
        throw 'P04_POSITION_BELOW_PARTMGR'
    }
    return 'P04_PROBE_FIRST_BOUND'
}
