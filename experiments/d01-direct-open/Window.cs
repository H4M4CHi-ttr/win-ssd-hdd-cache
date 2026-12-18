// Fixed .NET Framework adapter. Build alongside Bridge.cs and BeginReceipt.cs.
// The rehearsal compiles its own paths into a different binary. No caller
// chooses an executable, a command, a device name or an output directory.
namespace D01Open {
    using System;
    using System.Diagnostics;
    using System.IO;
    using System.Security.Cryptography;
    using System.Text;
    using System.Threading;
    using System.Threading.Tasks;

    public sealed class Window {
        public int? WatchExit, IssuerExit, CollectorExit;
        public bool Armed, CleanBegin, Sent, Complete, CopyComplete, ErrorComplete;
        public bool IssuerStarted, CollectorStarted, TraceStopped;
        // Exact descriptor field lengths on read-only prechecks, never identifier bytes.
        public int InterfaceSerialBytes, NumberedSerialBytes;
        public long StartQpc, EndQpc, StdoutBytes;
        public string Phase = "initial";
        public string Error, NotificationError;
        private const string Watch="--watch";
        private const string Run="--one-lab-window";
#if D01_PIPE_REHEARSAL
        private static readonly string Home = Path.GetFullPath(Environment.CurrentDirectory);
        private static readonly string Program = typeof(Window).Assembly.Location;
        private static readonly string Collector = Program;
#else
        private const string Home=@"C:\P04-Lab\one-io-run";
        private const string Program=Home+@"\open-guest.exe";
        private const string Collector=Home+@"\collector.exe";
#endif
        private static void Need(bool ok,string error){
            if(!ok)throw new InvalidOperationException(error);
        }
        private static int Width(string token){
            if(token=="14")return 14;
            if(token=="36")return 36;
            throw new InvalidOperationException("unrecognized serial width");
        }
        private static string Location(string name){return Path.Combine(Home,name);}
        private static void Save(string name,byte[] bytes){
            using(var f=new FileStream(Location(name),FileMode.CreateNew,FileAccess.Write,FileShare.None)){
                f.Write(bytes,0,bytes.Length);f.Flush(true);
            }
        }
        private static Process Start(string path,string args,bool input){
            var cfg=new ProcessStartInfo(path,args);
            cfg.UseShellExecute=false;cfg.CreateNoWindow=true;cfg.WorkingDirectory=Home;
            cfg.RedirectStandardOutput=true;cfg.RedirectStandardError=true;cfg.RedirectStandardInput=input;
            return Process.Start(cfg);
        }
        private static bool WaitWatch(Process p,Guid guid){
            var clock=Stopwatch.StartNew();
            while(!p.HasExited&&clock.ElapsedMilliseconds<3500){
                if(File.Exists(Location("open.watching"))){
                    byte[] bytes=null;
                    try{bytes=File.ReadAllBytes(Location("open.watching"));}catch(IOException){}
                    if(bytes!=null){
                        var actual=new byte[16];
                        if(bytes.Length!=32)return false;
                        Buffer.BlockCopy(bytes,0,actual,0,16);
                        return new Guid(actual)==guid&&BitConverter.ToInt64(bytes,24)==p.Id;
                    }
                }
                Thread.Sleep(10);
            }
            return false;
        }
        // Redirected .NET Framework pipes can tie up a pool worker until
        // EOF. Keep the four lifetime reads off the permit reader's queue.
        private static Task<string> Drain(StreamReader reader){
            return Task.Factory.StartNew<string>(reader.ReadToEnd,CancellationToken.None,
                TaskCreationOptions.LongRunning,TaskScheduler.Default);
        }
        private bool Retire(Process p,Task<string> error,string role,out int? status,Task<string> silent=null){
            status=null;
            if(p==null)return false;
            try{
                if(!p.WaitForExit(1000)&&role!="watch"){
                    try{p.Kill();}catch(InvalidOperationException){}
                }
                if(!p.WaitForExit(role=="watch"?14000:2500))return false;
                status=p.ExitCode;
                if(error==null)return false;
                bool drained=silent==null?error.Wait(1500):Task.WaitAll(new Task[]{error,silent},1500);
                if(!error.IsCompleted)return false;
                byte[] bytes=Encoding.UTF8.GetBytes(error.Result);
                Need(bytes.Length<=65536,"stderr limit");
                Save(role+".stderr.txt",bytes);
                return drained&&bytes.Length==0&&(silent==null||silent.Result.Length==0);
            }catch(Exception){return false;}
            finally{p.Dispose();}
        }
        private static string Digest(string p){
            using(var f=File.OpenRead(p))
            using(var h=SHA256.Create())return BitConverter.ToString(h.ComputeHash(f)).Replace("-","");
        }
        public void Measure(string imageDigest){
            if(Phase!="initial")throw new InvalidOperationException("already used");
            var nonce=Guid.NewGuid();
            Process watch=null,actor=null,proc=null;
            Task<string> we=null,wo=null,ae=null,ce=null;
            P04BeginReceipt receipt=null;
            var archive=new MemoryStream();
            try{
                Phase="admission";
#if !D01_PIPE_REHEARSAL
                Need(Environment.MachineName=="P04-L2-TEST"&&Environment.Is64BitProcess&&
                  Digest(Program)==imageDigest&&
                  Digest(Collector)=="35FB566D95BD8B4E619F07AE141B25BE7AEDDC3FC8785267690CA5D571385F7D","guest scope");
#else
                Need(imageDigest=="synthetic-only","wrong rehearsal");
#endif
                var ticket=new byte[32];
                Buffer.BlockCopy(new int[]{0xd012,1,0,1},0,ticket,0,16);
                Buffer.BlockCopy(nonce.ToByteArray(),0,ticket,16,16);
                Save("open.admit",ticket);
                Phase="watch";
                watch=Start(Program,Watch,false);
                we=Drain(watch.StandardError);
                wo=Drain(watch.StandardOutput);
                Need(WaitWatch(watch,nonce),"watch receipt");
                Armed=true;
                Phase="actor";
                actor=Start(Program,Run,true);IssuerStarted=true;
                ae=Drain(actor.StandardError);
                var ready=actor.StandardOutput.ReadLineAsync();
                Need(ready.Wait(5000)&&ready.Result!=null,"no ready");
                var fields=ready.Result.Split(' ');
                Need(fields.Length==3&&fields[0]=="D01_OPEN_READY","invalid ready");
                int first=Width(fields[1]),second=Width(fields[2]);
                Need(!watch.HasExited&&!actor.HasExited,"issuer retired before collection");
                InterfaceSerialBytes=first;
                NumberedSerialBytes=second;
                Phase="collector";
                StartQpc=Stopwatch.GetTimestamp();
                var age=Stopwatch.StartNew();
                proc=Start(Collector,P04BeginReceipt.Arguments,false);CollectorStarted=true;
                ce=Drain(proc.StandardError);
                receipt=new P04BeginReceipt(proc,age,archive);
                Need(receipt.TakeOnce()&&!watch.HasExited,"no begin");
                CleanBegin=true;
                Phase="armed handoff";
                Bridge.Send(actor,proc,receipt,archive,StartQpc,nonce);
                Sent=true;
                actor.StandardInput.Close();
                var tail=actor.StandardOutput.ReadToEndAsync();
                Phase="termination";
                Need(proc.WaitForExit(7500)&&actor.WaitForExit(3500)&&watch.WaitForExit(1000),"child deadline");
                Need(tail.Wait(1000)&&tail.Result.Length==0,"unexpected actor output");
            }catch(Exception e){
                Error=e.GetType().Name;
            }finally{
                try{
                    if(Error!=null){
                        try{Save("open.abort",new byte[]{1});}
                        catch(Exception e){NotificationError=e.GetType().Name;}
                        if(actor!=null)try{actor.StandardInput.Close();}catch(Exception){}
                    }
                }finally{
                    bool okAct=Retire(actor,ae,"issuer",out IssuerExit);
                    // Revocation prevents new issuer work, but does not revoke
                    // the consumer's opportunity to deliver the bounded tail.
                    if(proc!=null&&StartQpc>0){
                        try{
                            long elapsed=Stopwatch.GetTimestamp()-StartQpc;
                            long remaining=8*Stopwatch.Frequency-elapsed;
                            if(elapsed>=0&&remaining>0)
                                proc.WaitForExit((int)(remaining*1000/Stopwatch.Frequency));
                        }catch(Exception){}
                    }
                    ErrorComplete=Retire(proc,ce,"collector",out CollectorExit);
                    bool okWatch=Retire(watch,we,"watch",out WatchExit,wo);
                    try{
                        if(receipt!=null){
                            try{CopyComplete=receipt.Copy.Wait(1500);}catch(Exception){}
                            if(receipt.Copy.IsCompleted){
                                var bytes=archive.ToArray();StdoutBytes=bytes.Length;
                                if(bytes.Length<=1048576)Save("collector.stdout.bin",bytes);
                            }
                        }
                        TraceStopped=File.Exists(Location("open.stopped"))&&WatchExit==0&&
                            !File.Exists(Location("open.expired"));
                        Complete=Error==null&&okAct&&okWatch&&TraceStopped&&CleanBegin&&Sent&&
                           ErrorComplete&&CopyComplete&&CollectorExit==4&&IssuerExit==0&&
                           StdoutBytes>208&&File.Exists(Location("open.issuer"))&&File.Exists(Location("open.final"));
                    }finally{archive.Dispose();EndQpc=Stopwatch.GetTimestamp();}
                }
            }
        }
    }
}
