// ADR-021. Only the separately compiled L2 library can perform I/O.
// The controller owns target binding, the gates, both filters and recovery.
// No path to disk preparation, locking, dismounting, retries or arbitrary FSCTLs.
#if (D01_EXTEND_FAKE && D01_EXTEND_GUEST) || (!D01_EXTEND_FAKE && !D01_EXTEND_GUEST)
#error Select exactly one transport
#endif
using System;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
using Microsoft.Win32.SafeHandles;

public sealed class D01ExtendWindow : IDisposable {
    public sealed class Evidence {
        public string session,role,payload;
        public string[] anchor,before,after;
        public long boot,frequency;
        public long[] ticks=new long[10];
        public uint pid,tid,code,error,bytes;
        public int calls;
        public bool success,same_handle,complete;
    }
    private const uint Query=0x90064, Extend=0x900f0, Extents=0x560000;
    private const long MiB=1L<<20;
    private static int reserved;
    private readonly object sync=new object();
    private readonly Evidence log=new Evidence();
    public Evidence Result { get {return log;} }
    private int step;
    public object[][] BeforeOrder {get;private set;}
    public object[][] AfterOrder {get;private set;}
    private string link,device;
    private ulong serial;
    private long baseSectors;
    private byte[] grown;
    private uint caller;
    private static void Need(bool ok) {
        if(!ok)throw new InvalidOperationException("D01 extension held");
    }
    private void Enter(int n) {
        int prior=step;
        step=-1; // any exception consumes the window
        Need(prior==n && (n==0 || caller==ThreadId()));
    }
    private void Stamp(int index) {
        long stamp=Now();
        Need(stamp>0 && (index==0 || stamp>log.ticks[index-1]));
        log.ticks[index]=stamp;
    }
    private static string[] Pair(byte[] extent,byte[] ntfs) {
        return new[]{Convert.ToBase64String(extent),Convert.ToBase64String(ntfs)};
    }
    private byte[] Read(uint code,int length) {
        uint count,error;
        var reply=new byte[length];
        Need(Call(code,null,reply,out error,out count) && count==length);
        return reply;
    }
    private byte[] CheckExtent(int mib){
        Need(LinkMatches(link,device));
        byte[] b=Read(Extents,32);
        Need(BitConverter.ToUInt32(b,0)==1 && BitConverter.ToUInt32(b,8)==1 &&
             BitConverter.ToInt64(b,16)==MiB && BitConverter.ToInt64(b,24)==mib*MiB);
        return b;
    }
    private long Validate(byte[] b) {
        long sectors=BitConverter.ToInt64(b,8);
        Need(serial!=0 && BitConverter.ToUInt64(b,0)==serial &&
             BitConverter.ToInt32(b,40)==512 && BitConverter.ToInt32(b,44)==4096 &&
             sectors>0 && sectors<=67584 && BitConverter.ToInt64(b,16)==sectors/8);
        return sectors;
    }
    // Called once after preparing the empty 32 MiB NTFS partition. The L1
    // supervisor independently verifies the iSCSI instance and excludes the OS.
    public void Prepare(string volume,string ntName,string session,long boot,bool protectedArm){
        lock(sync){
            Enter(0);
            Need(Interlocked.CompareExchange(ref reserved,1,0)==0);
            Guid id;
            Need(boot>0 && volume!=null && volume.Length==48 &&
                volume.StartsWith(@"\\?\Volume{",StringComparison.Ordinal) &&
                Guid.TryParseExact(volume.Substring(10),"B",out id) && id!=Guid.Empty);
            Need(System.Text.RegularExpressions.Regex.IsMatch(ntName,@"\A\\Device\\HarddiskVolume[0-9]+\z"));
            Need(System.Text.RegularExpressions.Regex.IsMatch(session,@"\A[0-9a-f]{32}\z") && session!=new string('0',32));
            link=volume.Substring(4);device=ntName;
            log.boot=boot; log.session=session; log.role=protectedArm?"deny":"pass";
            log.pid=ProcessId();caller=log.tid=ThreadId();log.frequency=Stopwatch.Frequency;
            Need(caller!=0 && log.pid!=0 && log.frequency>0 && LinkMatches(link,device));
            Open(volume);
            byte[] ext=CheckExtent(32), b=Read(Query,96);
            serial=BitConverter.ToUInt64(b,0);baseSectors=Validate(b);
            Need(baseSectors==65535 || baseSectors==65536);
            log.anchor=Pair(ext,b);
            step=1;
        }
    }
    // One external partition-only GROW has finished. Refuse automatic NTFS growth.
    // Both filters have emitted Start; neither has attached yet.
    public void StartAttach(){
        lock(sync){
            Enter(1);
            grown=CheckExtent(33);
            Need(Validate(Read(Query,96))==baseSectors);
            Stamp(0);step=2;
        }
    }
    public void Attached(){
        lock(sync){
            Enter(2);Stamp(1);grown=CheckExtent(33);
            BeforeOrder=D01ExtendInstances.Order(device,false);
            step=3;
        }
    }
    // Between the independent PRE and POST gates. No volume control
    // other than the two queries and a single synchronous request.
    public void Measure(){
        lock(sync){
            Enter(3);
            Need(LinkMatches(link,device));
            Stamp(2);byte[] before=Read(Query,96);Stamp(3);
            log.before=Pair(grown,before);
            Need(Validate(before)==baseSectors && 67584-baseSectors>=8);
            byte[] input=BitConverter.GetBytes(67584L);
            log.code=Extend;log.payload=Convert.ToBase64String(input);
            Stamp(4);log.calls=1;
            log.success=Call(Extend,input,null,out log.error,out log.bytes);
            Stamp(5);
            Stamp(6);byte[] after=Read(Query,96);Stamp(7);
            log.after=Pair(grown,after);
            Validate(after);
            step=4;
        }
    }
    // After the independent POST. Re-read the extent on the held object.
    public void StartUnload(){
        lock(sync){
            Enter(4);
            log.after[0]=Convert.ToBase64String(CheckExtent(33));
            AfterOrder=D01ExtendInstances.Order(device,true);
            Need(AfterOrder.Length==BeforeOrder.Length);
            for(int i=0;i<BeforeOrder.Length;++i)
                for(int j=0;j<3;++j)Need(Object.Equals(AfterOrder[i][j],BeforeOrder[i][j]));
            log.same_handle=true;
            Stamp(8);step=5;
        }
    }
    public void Seal(){
        lock(sync){
            Enter(5);Stamp(9);log.complete=true;step=6;
        }
    }
    public void Dispose(){lock(sync){step=-1;Close();}}

#if D01_EXTEND_GUEST
    private SafeFileHandle handle;
    [DllImport("kernel32.dll",EntryPoint="CreateFileW",ExactSpelling=true,CharSet=CharSet.Unicode,SetLastError=true)]
    private static extern SafeFileHandle CreateFile(string path,uint access,uint share,IntPtr sa,uint disposition,uint flags,IntPtr template);
    [DllImport("kernel32.dll",SetLastError=true)]
    private static extern bool DeviceIoControl(SafeFileHandle h,uint code,byte[] p,int n,[Out] byte[] q,int m,out uint bytes,IntPtr ov);
    [DllImport("kernel32.dll",EntryPoint="QueryDosDeviceW",ExactSpelling=true,CharSet=CharSet.Unicode,SetLastError=true)]
    private static extern uint DosLink(string name,[Out] char[] chars,uint capacity);
    [DllImport("kernel32.dll",EntryPoint="GetCurrentThreadId")]
    private static extern uint ThreadId();
    [DllImport("kernel32.dll",EntryPoint="GetCurrentProcessId")]
    private static extern uint ProcessId();
    private static long Now(){return Stopwatch.GetTimestamp();}
    private static bool LinkMatches(string name,string expected){
        Need(Environment.Is64BitProcess && Environment.MachineName=="P04-L2-TEST");
        char[] result=new char[512];
        uint count=DosLink(name,result,(uint)result.Length);
        int len=Array.IndexOf(result,'\0');
        return len>0 && count>len && count<=result.Length &&
            String.Equals(new string(result,0,len),expected,StringComparison.OrdinalIgnoreCase);
    }
    private void Open(string path){
        handle=CreateFile(path,0xc0000000,3,IntPtr.Zero,3,0,IntPtr.Zero);
        Need(!handle.IsInvalid);
    }
    private void Close(){if(handle!=null)handle.Dispose();}
    private bool Call(uint code,byte[] input,byte[] output,out uint error,out uint count){
        bool ok=DeviceIoControl(handle,code,input,input==null?0:input.Length,
                                output,output==null?0:output.Length,out count,IntPtr.Zero);
        error=ok?0u:(uint)Marshal.GetLastWin32Error();
        return ok;
    }
#else
    // No OS handles or P/Invoke compiled in the synthetic variant.
    internal static int FakeCalls;
    private static readonly string mode=Environment.GetCommandLineArgs()[1];
    private static int extents,queries;
    private static long ticks;
    private static uint ThreadId(){return 51;}
    private static uint ProcessId(){return 71;}
    private static long Now(){return (ticks+=100);}
    private static bool LinkMatches(string name,string expected){return mode!="identity" || extents<3;}
    private void Open(string path){}
    private void Close(){}
    private bool Call(uint code,byte[] input,byte[] b,out uint error,out uint count){
        error=0;count=0;
        if(code==Extend){
            ++FakeCalls;Need(BitConverter.ToInt64(input,0)==67584 && input.Length==8 && b==null);
            if(mode=="deny"){error=5;return false;}
            return true;
        }
        count=(uint)b.Length;
        if(code==Extents){
            BitConverter.GetBytes(mode=="disks"?2:1).CopyTo(b,0);
            BitConverter.GetBytes(1).CopyTo(b,8);
            BitConverter.GetBytes(MiB).CopyTo(b,16);
            BitConverter.GetBytes((extents++==0 || mode=="gap"?32:33)*MiB).CopyTo(b,24);
        }else{
            Need(code==Query);
            ++queries;
            long sectors=((FakeCalls>0 && mode!="deny") || (queries>1 && mode=="early"))?67583:65535;
            BitConverter.GetBytes(mode=="badpost" && FakeCalls>0?16L:15L).CopyTo(b,0);
            BitConverter.GetBytes(sectors).CopyTo(b,8);
            BitConverter.GetBytes(sectors/8).CopyTo(b,16);
            BitConverter.GetBytes(mode=="geometry"?4096:512).CopyTo(b,40);
            BitConverter.GetBytes(mode=="mode"?512:4096).CopyTo(b,44);
            if(mode=="short")--count;
        }
        return true;
    }
#endif
}
