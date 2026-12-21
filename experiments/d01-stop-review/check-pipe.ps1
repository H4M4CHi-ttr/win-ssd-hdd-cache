# Run after prepare.py. Compare generated rows, including case and order, with
# the published synthetic outputs. No captures, device access or log writes.
$ErrorActionPreference = 'Stop'
$names = @(
    'order197', 'attribution198', 'issue199', 'binding200', 'elimination201',
    'fixture202', 'siblings203', 'read205', 'reference206', 'order207',
    'population208', 'population209', 'window210', 'boundary211', 'epoch212',
    'layout213', 'pattern214', 'lifetime215', 'owner216'
)
foreach ($name in $names) {
    $actual = @(& (Join-Path $PSScriptRoot "pipe/pipe-$name.ps1"))
    if ($name -eq 'order197') {
        if ($actual.Count -ne 7 -or $actual[-1] -cnotlike 'PASS:*') { throw "Missing assertions for $name" }
        Write-Output "$name OK"
        continue
    }
    $expected = @(Import-Csv -LiteralPath (Join-Path $PSScriptRoot "results/pipe-$name.csv"))
    if (!$actual.Count -or $expected.Count -ne $actual.Count) { throw "Row count mismatch for $name" }
    $got = @($actual | ConvertTo-Csv)
    $want = @(Get-Content -LiteralPath (Join-Path $PSScriptRoot "results/pipe-$name.csv"))
    if ($got.Count -ne $want.Count) { throw "CSV length mismatch for $name" }
    for ($i = 0; $i -lt $got.Count; $i++) {
        if ($got[$i] -cne $want[$i]) { throw "$name mismatch at row $i" }
    }
    Write-Output "$name OK ($($actual.Count))"
}
