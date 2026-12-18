// Synthetic transport only. No drive enumeration, ETW or live calls.
#if !D01_EXTEND_FAKE
#error Only compiled with the in-memory adapter
#endif
using System;
using System.IO;
using System.Text;

internal static class ExtendTrialTest {
    internal static int Main(string[] args) {
        if (args.Length != 1) return 2;
        var mode=args[0];
        var w=new D01ExtendWindow();
        try {
            w.Prepare(@"\\?\Volume{dd776644-aaaa-bbbb-cccc-aaaabbbbcccc}",@"\Device\HarddiskVolume8",
                      new string(mode=="deny"?'d':'a',32), mode=="deny"?52:51, mode=="deny");
            w.StartAttach(); w.Attached();
            if(w.BeforeOrder.Length!=3 || (string)w.BeforeOrder[1][0]!="D01VETO")return 11;
            w.Measure();
            w.StartUnload();w.Seal();
            if(w.AfterOrder.Length!=3 || (string)w.AfterOrder[2][0]!="d01witness")return 12;
            if (mode!="pass" && mode!="deny") return 3;
            var a=w.Result;
            if(!a.complete || a.calls!=1 || D01ExtendWindow.FakeCalls!=1 ||
                a.success!=(mode=="pass") || a.error!=(mode=="deny"?5:0) ||
                a.bytes!=0 || a.ticks.Length!=10 || !a.same_handle ||
                BitConverter.ToInt64(Convert.FromBase64String(a.payload),0)!=67584 ||
                (BitConverter.ToInt64(Convert.FromBase64String(a.after[1]),8)
                   != (mode=="pass"?67583:65535))) return 4;
            for(int i=0;i<9;i++)if(a.ticks[i]>=a.ticks[i+1])return 5;
            try{w.Measure();return 6;}catch(InvalidOperationException){}
            if(D01ExtendWindow.FakeCalls!=1)return 7;
            // Same wire format used by ConvertTo-Json in the private guest.
            var encoder=new System.Web.Script.Serialization.JavaScriptSerializer();
            Console.WriteLine(encoder.Serialize(a));
            Console.WriteLine(encoder.Serialize(w.BeforeOrder));
            Console.WriteLine(encoder.Serialize(w.AfterOrder));
        } catch (InvalidOperationException) {
            if(mode=="pass" || mode=="deny" || w.Result.complete)return 8;
            if(D01ExtendWindow.FakeCalls!=((mode=="badpost" || mode=="stackchanged")?1:0))return 9;
            try{w.Measure();return 10;}catch(InvalidOperationException){}
            Console.WriteLine("HELD "+mode);
        } finally {w.Dispose();}
        return 0;
    }
}
