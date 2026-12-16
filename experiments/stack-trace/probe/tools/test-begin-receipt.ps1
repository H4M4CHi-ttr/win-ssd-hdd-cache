# Offline only. No child processes or device operations.
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$source = Get-Content -Raw -LiteralPath (Join-Path $PSScriptRoot 'BeginReceipt.cs')
Add-Type -TypeDefinition ($source + @'
public sealed class P04MockSource : MemoryStream {
    private readonly ManualResetEvent release = new ManualResetEvent(false);
    private readonly ManualResetEvent waiting = new ManualResetEvent(false);
    private readonly int split;
    private P04MockSource(byte[] data, int first) : base(data) { split = first; }
    public override int Read(byte[] buffer, int at, int count) {
        if (Position == Length) {
            waiting.Set();
            if (!release.WaitOne(3000)) throw new TimeoutException();
        }
        return base.Read(buffer, at, Position == 0 ? Math.Min(count,split) : count);
    }
    public static void Check(byte[] data, int first, bool accept) {
        using (var self = Process.GetCurrentProcess())
        using (var output = new MemoryStream())
        using (var src = new P04MockSource(data, first))
        using (src.waiting)
        using (src.release) {
            var gate = new P04BeginReceipt(self, Stopwatch.StartNew(), output, src);
            try {
                if (!src.waiting.WaitOne(2000) || gate.Copy.IsCompleted ||
                    gate.TakeOnce() != accept || gate.StillOpen != accept || gate.TakeOnce())
                    throw new Exception("P04_WINDOW_MISMATCH");
            } finally {
                src.release.Set();
                if (!gate.Copy.Wait(2000)) throw new TimeoutException();
            }
            if (gate.StillOpen || output.Length != data.Length)
                throw new Exception("P04_WINDOW_RETIRED");
        }
    }
}
'@)
$file = Join-Path $PSScriptRoot '../../../../tests/fixtures/capture-probe-v1/read-pair.hex'
$hex = (Get-Content -Raw -LiteralPath $file) -replace '\s',''
[byte[]]$prefix = foreach ($i in 0..207) { [Convert]::ToByte($hex.Substring(2*$i, 2), 16) }
if (![P04BeginReceipt]::Clean($prefix)) { throw 'P04_LITERAL_REJECTED' }
[P04MockSource]::Check($prefix, 7, $true)
foreach ($first in 7,208,209) {
    [P04MockSource]::Check([byte[]]($prefix + 0), $first, $false)
}
foreach ($i in 0..207) {
    $copy = $prefix.Clone()
    $copy[$i] = $copy[$i] -bxor 1
    if ([P04BeginReceipt]::Clean($copy)) { throw 'P04_MUTATION_ACCEPTED' }
    if ([P04BeginReceipt]::Clean([byte[]]::new($i))) { throw 'P04_SHORT_ACCEPTED' }
}
if ([P04BeginReceipt]::Clean([byte[]]($prefix + 0))) { throw 'P04_LONG_ACCEPTED' }
$prefix[32] = $prefix[96] = 0
if ([P04BeginReceipt]::Clean($prefix)) { throw 'P04_ZERO_SESSION' }
$prefix[39] = $prefix[103] = 255
if (![P04BeginReceipt]::Clean($prefix)) { throw 'P04_HIGH_SESSION' }
Write-Output 'P04_BEGIN_RECEIPT_PASS'
