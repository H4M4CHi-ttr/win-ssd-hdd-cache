// Compile with the unchanged P04 BeginReceipt.cs. No launch, session,
// device I/O or environment discovery. The guest controller owns the jobs.
namespace D01Open {
    using System;
    using System.Diagnostics;
    using System.IO;
    using System.Globalization;
    public static class Bridge {
        public const int Gates=11;
        public static void Send(Process issuer, Process collector,
            P04BeginReceipt receipt, MemoryStream archive, long started, Guid nonce) {
            if (!issuer.StartInfo.RedirectStandardInput || !issuer.StartInfo.RedirectStandardOutput ||
                issuer.StartInfo.Arguments != "--one-lab-window" || issuer.HasExited ||
                collector.HasExited || !receipt.StillOpen || archive.Length != 208)
                throw new InvalidOperationException("D01_BRIDGE_SETUP");
            Serve(issuer.StandardOutput,issuer.StandardInput.BaseStream,archive.ToArray(),
                collector.Id,started,nonce,delegate{return receipt.StillOpen && !issuer.HasExited;},
                Stopwatch.GetTimestamp,Stopwatch.Frequency);
        }
        internal static void Serve(TextReader lines, Stream output, byte[] header,
            int pid, long launch, Guid nonce, Func<bool> live, Func<long> now, long frequency) {
            if(!BitConverter.IsLittleEndian || pid<=0 || nonce==Guid.Empty || launch<=0 ||
                frequency<1000 || frequency>10000000000L || !P04BeginReceipt.Clean(header))
                throw new InvalidOperationException("D01_HEADER");
            long limit=checked(launch+frequency*5/2);
            var go=new byte[240];
            Buffer.BlockCopy(header,0,go,0,208);
            Buffer.BlockCopy(BitConverter.GetBytes((long)pid),0,go,208,8);
            Buffer.BlockCopy(BitConverter.GetBytes(launch),0,go,216,8);
            Buffer.BlockCopy(nonce.ToByteArray(),0,go,224,16);
            long initial=now();
            if(initial<launch || initial-launch>=frequency*4/5 || !live())
                throw new InvalidOperationException("D01_BEGIN_AGE");
            output.Write(go,0,go.Length);
            output.Flush();
            for(int index=1;index<=Gates;++index){
                long left=limit-now();
                if(left<=0 || !live())throw new InvalidOperationException("D01_RETIRED");
                var line=lines.ReadLineAsync();
                if(!line.Wait((int)Math.Min(2500L,Math.Max(1L,left*1000/frequency))) ||
                    line.Result!="D01_PERMIT "+index.ToString(CultureInfo.InvariantCulture))
                    throw new InvalidOperationException("D01_REQUEST");
                long tick=now();
                if(tick<initial || tick>=limit || !live())throw new InvalidOperationException("D01_CLOSED");
                var ack=new byte[16];
                Buffer.BlockCopy(BitConverter.GetBytes((long)index),0,ack,0,8);
                Buffer.BlockCopy(BitConverter.GetBytes(tick),0,ack,8,8);
                output.Write(ack,0,ack.Length);
                output.Flush();
            }
        }
    }
}
