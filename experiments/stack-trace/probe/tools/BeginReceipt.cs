// Windows PowerShell host adapter for one private, independently pinned collector.
// Does not start a process or issue I/O to any device. The caller owns termination.
using System;
using System.Diagnostics;
using System.IO;
using System.Threading;
using System.Threading.Tasks;

public sealed class P04BeginReceipt
{
    public const string Arguments = "collect --experimental-live --duration-ms 5000 --stream-begin";
    private const int FirstBytes = 64 + 144;
    private const int Limit = 1048576;
    private readonly Process child;
    private readonly Stopwatch age;
    private readonly TaskCompletionSource<bool> prefix = new TaskCompletionSource<bool>();
    private int taken;
    private int state; // 0 waiting, 1 acquired, 2 retired
    public Task Copy { get; private set; }

    // Match every field, including padding, with the two session fields bound
    // to each other. Never echo the session or bytes in an error.
    public static bool Clean(byte[] bytes)
    {
        if (bytes == null || bytes.Length != FirstBytes) return false;
        var expected = new byte[FirstBytes];
        Buffer.BlockCopy(System.Text.Encoding.ASCII.GetBytes("WCHP04AR"), 0, expected, 0, 8);
        Buffer.BlockCopy(System.Text.Encoding.ASCII.GetBytes("WCHP04RS"), 0, expected, 64, 8);
        expected[8] = expected[16] = expected[40] = 1;
        expected[12] = 64;
        expected[20] = 144;
        expected[24] = 96;
        expected[49] = expected[53] = 16;
        expected[72] = expected[92] = expected[104] = expected[112] = 1;
        expected[76] = expected[80] = 144;
        expected[84] = 96;
        expected[120] = expected[124] = 1;
        expected[136] = 7;
        bool nonzero = false;
        for (int i = 0; i < 8; ++i) {
            byte b = bytes[32 + i];
            if (b != 0) nonzero = true;
            expected[32 + i] = expected[96 + i] = b;
        }
        for (int i = 0; i < FirstBytes; ++i)
            if (bytes[i] != expected[i]) return false;
        return nonzero;
    }

    public P04BeginReceipt(Process collector, Stopwatch startedBeforeLaunch, MemoryStream archive)
        : this(collector, startedBeforeLaunch, archive, Pipe(collector)) { }

    private static Stream Pipe(Process collector)
    {
        if (collector.StartInfo.Arguments != Arguments || !collector.StartInfo.RedirectStandardOutput ||
            !collector.StartInfo.RedirectStandardError)
            throw new InvalidOperationException("P04_RECEIVER_SETUP");
        return collector.StandardOutput.BaseStream;
    }

    internal P04BeginReceipt(Process collector, Stopwatch startedBeforeLaunch, MemoryStream archive, Stream input)
    {
        if (!startedBeforeLaunch.IsRunning || archive.Length != 0 || archive.Position != 0 || !archive.CanWrite)
            throw new InvalidOperationException("P04_RECEIVER_SETUP");
        child = collector;
        age = startedBeforeLaunch;
        Copy = Task.Factory.StartNew(() => Pump(input, archive), CancellationToken.None,
                                     TaskCreationOptions.LongRunning, TaskScheduler.Default);
    }

    private void Pump(Stream input, MemoryStream archive)
    {
        try {
            byte[] block = new byte[8192];
            int got = 0;
            while (got < FirstBytes) {
                // Read past the prefix when the pipe already contains a tail.
                int n = input.Read(block, got, block.Length - got);
                if (n == 0) return;
                if (got + n > FirstBytes) Interlocked.Exchange(ref state, 2);
                archive.Write(block, got, n);
                got += n;
            }
            byte[] header = new byte[FirstBytes];
            Buffer.BlockCopy(block, 0, header, 0, FirstBytes);
            prefix.TrySetResult(got == FirstBytes && Clean(header));
            int count;
            while ((count = input.Read(block, 0, block.Length)) != 0) {
                // The collector emits the suffix only after collection ends.
                // Retire before exposing even its first byte to the sink.
                Interlocked.Exchange(ref state, 2);
                if (archive.Length + count > Limit) throw new InvalidDataException("P04_OUTPUT_LIMIT");
                archive.Write(block, 0, count);
            }
        } finally {
            Interlocked.Exchange(ref state, 2);
            prefix.TrySetResult(false);
        }
    }

    // A timeout consumes the opportunity. The caller must still drain Copy
    // and stderr, verify exit, and independently check the complete archive.
    public bool TakeOnce()
    {
        if (Interlocked.Exchange(ref taken, 1) != 0) return false;
        long left = 800 - age.ElapsedMilliseconds;
        if (left > 0 && prefix.Task.Wait((int)left) && prefix.Task.Result &&
            Interlocked.CompareExchange(ref state, 1, 0) == 0 &&
            StillOpen && age.ElapsedMilliseconds < 800) return true;
        Interlocked.Exchange(ref state, 2);
        return false;
    }

    // Recheck immediately before the operation. This samples the consumer's
    // observations, not bytes still in transit or the future state of the probe.
    public bool StillOpen {
        get {
            return !Copy.IsCompleted && !child.HasExited && age.IsRunning &&
                   age.ElapsedMilliseconds < 5000 && Volatile.Read(ref state) == 1;
        }
    }
}
