// A real three-process Windows pipe rehearsal. The fake children have
// no imports or code paths into ETW, devices, PnP, Hyper-V or drivers.
#if D01_PIPE_REHEARSAL
using System;
using System.Diagnostics;
using System.IO;
using System.Threading;
using D01Open;
class PipeRehearsal {
    static void Need(bool ok){if(!ok)throw new Exception("D01_PIPE_ASSERT");}
    static void Store(string name,byte[] b){
        using(var f=File.Open(name,FileMode.CreateNew,FileAccess.Write,FileShare.None)){f.Write(b,0,b.Length);}
    }
    static byte[] ReadExact(Stream input,int n){
        byte[] b=new byte[n];int pos=0;
        while(pos<n){int j=input.Read(b,pos,n-pos);Need(j>0);pos+=j;}
        return b;
    }
    static int Watch(){
        var ticket=File.ReadAllBytes("open.admit");
        var b=new byte[32];
        Buffer.BlockCopy(ticket,16,b,0,16);
        Buffer.BlockCopy(BitConverter.GetBytes((long)Process.GetCurrentProcess().Id),0,b,24,8);
        Store("open.watching",b);
        var clock=Stopwatch.StartNew();
        while(clock.ElapsedMilliseconds<6000){
            if(File.Exists("open.stopped"))return 0;
            if(File.Exists("open.abort"))return 4;
            Thread.Sleep(4);
        }
        return 5;
    }
    static int Agent(){
        if(File.Exists("bad.serial.width")){
            Console.WriteLine("D01_OPEN_READY 36 15");
            return Console.OpenStandardInput().ReadByte()<0?4:10;
        }
        Console.WriteLine("D01_OPEN_READY 36 14");
        var source=Console.OpenStandardInput();
        var go=ReadExact(source,240);
        Need(BitConverter.ToUInt64(go,208)!=0&&go[0]==87&&go[32]==7);
        Need(BitConverter.ToInt64(go,216)<=Stopwatch.GetTimestamp());
        for(int i=1;i<=11;++i){
            if(i==7&&File.Exists("hold.on.seven")){
                Store("open.incomplete",new byte[]{1});Store("open.stopped",new byte[]{2});return 4;
            }
            long asked=Stopwatch.GetTimestamp();
            Console.WriteLine("D01_PERMIT "+i);
            var a=ReadExact(source,16);
            long seen=Stopwatch.GetTimestamp(),ack=BitConverter.ToInt64(a,8);
            long launch=BitConverter.ToInt64(go,216),freq=Stopwatch.Frequency;
            Need(BitConverter.ToInt64(a,0)==i&&launch<=asked&&asked<=ack&&ack<=seen);
            Need(seen-launch<freq*5/2&&seen-asked<freq/4);
        }
        Store("open.issuer",new byte[]{1});
        Store("open.stopped",new byte[]{1});
        Store("open.final",new byte[]{1});
        return 0;
    }
    static int Collector(){
        var bytes=File.ReadAllBytes("marker-test.bin");
        var sink=Console.OpenStandardOutput();
        sink.Write(bytes,0,208);sink.Flush();
        Thread.Sleep(File.Exists("four.workers")?5000:File.Exists("hold.on.seven")?2600:650);
        sink.Write(bytes,208,bytes.Length-208);sink.Flush();
        return 4;
    }
    // Only the disposable rehearsal parent. Neither a guest setting nor
    // a production pool-size adjustment. Bound even a failed rehearsal.
    static void FourAvailable(ManualResetEvent release){
        int previous,ports;
        ThreadPool.GetMaxThreads(out previous,out ports);
        int limit=Math.Max(4,Environment.ProcessorCount);
        Need(limit<=64&&ThreadPool.SetMaxThreads(limit,ports));
        int min,io;
        ThreadPool.GetMinThreads(out min,out io);
        Need(ThreadPool.SetMinThreads(limit,io));
        var waiting=new CountdownEvent(limit-4);
        for(int j=4;j<limit;++j)
            Need(ThreadPool.QueueUserWorkItem(delegate{waiting.Signal();release.WaitOne(15000);}));
        Need(waiting.Wait(4000));
        var elapsed=Stopwatch.StartNew();
        int free;
        do{
            Thread.Sleep(30);
            ThreadPool.GetAvailableThreads(out free,out io);
        }while(free!=4&&elapsed.ElapsedMilliseconds<2000);
        Need(free==4);
    }
    static int Main(string[] a){
        try{
            if(a.Length==1&&a[0]=="--watch")return Watch();
            if(a.Length==1&&a[0]=="--one-lab-window")return Agent();
            if(String.Join(" ",a)==P04BeginReceipt.Arguments)return Collector();
            Need(a.Length==0);
            var release=new ManualResetEvent(false);
            var report=new Window();
            try{
                if(File.Exists("four.workers"))FourAvailable(release);
                report.Measure("synthetic-only");
            }finally{release.Set();}
            if(File.Exists("bad.serial.width")){
                Need(report.Armed&&report.IssuerStarted&&!report.CollectorStarted&&!report.Complete&&
                    report.StartQpc==0&&!report.Sent&&report.Phase=="actor"&&report.Error!=null&&
                    report.InterfaceSerialBytes==0&&report.NumberedSerialBytes==0&&File.Exists("open.abort"));
                Console.WriteLine("bad serial width held before collector launch");
                return 0;
            }
            bool hold=File.Exists("hold.on.seven");
            Console.WriteLine("{0} begin={1}, sent={2}, actor={3}, exit={4}, bytes={5}, complete={6}",
                report.Phase,report.CleanBegin,report.Sent,report.IssuerExit,report.CollectorExit,report.StdoutBytes,report.Complete);
            Need(report.Armed&&report.CleanBegin&&report.Complete!=hold);
            Need(report.InterfaceSerialBytes==36&&report.NumberedSerialBytes==14);
            Need(report.Sent!=hold);
            if(Directory.Exists("open.abort"))Need(report.NotificationError!=null);
            Need(report.CollectorExit==4&&report.ErrorComplete&&report.CopyComplete&&report.StdoutBytes==new FileInfo("marker-test.bin").Length);
            Need(Convert.ToBase64String(File.ReadAllBytes("collector.stdout.bin"))==Convert.ToBase64String(File.ReadAllBytes("marker-test.bin")));
            return 0;
        }catch(Exception e){Console.Error.WriteLine(e.Message);return 10;}
    }
}
#endif
