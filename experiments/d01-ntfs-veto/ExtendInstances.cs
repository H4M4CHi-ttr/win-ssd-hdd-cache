// ADR-021, pinned x64 INSTANCE_AGGREGATE_STANDARD_INFORMATION, NTFS only.
// This snapshots observed instance order. It does not attach anything.
using System;
using System.Collections.Generic;
using System.Globalization;
using System.Runtime.InteropServices;
using System.Text;
using System.Text.RegularExpressions;

internal static class D01ExtendInstances {
    private static void Need(bool ok) {
        if(!ok)throw new InvalidOperationException("Unverified filter order");
    }
    private sealed class Item {
        internal string Name,Instance,Altitude;
        internal uint Frame;
        internal decimal Level;
    }
    private static string Field(byte[] b,int n,int slot,bool optional) {
        int bytes=BitConverter.ToUInt16(b,slot), at=BitConverter.ToUInt16(b,slot+2);
        if(optional && bytes==0)return "";
        Need(at>=40 && (at&1)==0 && bytes>0 && (bytes&1)==0 && at<=n && bytes<=n-at);
        string text=new UnicodeEncoding(false,false,true).GetString(b,at,bytes);
        Need(text.IndexOf('\0')<0);
        return text;
    }
    private static Item Decode(byte[] b,int n,string device) {
        Need(n>=40 && n<=b.Length && BitConverter.ToUInt32(b,0)==0 &&
             BitConverter.ToUInt32(b,4)==1 && BitConverter.ToUInt32(b,8)==0 &&
             BitConverter.ToUInt32(b,16)==2);
        var row=new Item{Frame=BitConverter.ToUInt32(b,12),
            Name=Field(b,n,32,false),Instance=Field(b,n,20,true),Altitude=Field(b,n,24,false)};
        Need(String.Equals(Field(b,n,28,false),device,StringComparison.OrdinalIgnoreCase));
        // Do not round long fractional altitudes into ties.
        Need(Regex.IsMatch(row.Altitude,@"\A[0-9]{1,8}(\.[0-9]{1,16})?\z") &&
             decimal.TryParse(row.Altitude,NumberStyles.AllowDecimalPoint,CultureInfo.InvariantCulture,out row.Level));
        return row;
    }
    private static bool Same(string a,string b){
        if(!String.Equals(a,b,StringComparison.OrdinalIgnoreCase))return false;
        foreach(char c in a)Need(c<=127);
        return true;
    }
    internal static object[][] Order(string device,bool after) {
        var rows=new List<Item>();
        Collect(device,after,rows);
        Need(rows.Count>=2 && rows.Count<=128);
        rows.Sort((a,b)=>b.Level.CompareTo(a.Level));
        int upper=-1,lower=-1;
        var result=new object[rows.Count][];
        for(int i=0;i<rows.Count;++i) {
            var item=rows[i];
            Need(i==0 || rows[i-1].Level>item.Level);
            if(Same(item.Name,"D01Veto")){
                Need(upper<0 && item.Instance=="D01Manual" && item.Altitude=="226487.931");
                upper=i;
            }
            if(Same(item.Name,"D01Witness")){
                Need(lower<0 && item.Instance=="D01WitnessManual" && item.Altitude=="226487.930");
                lower=i;
            }
            result[i]=new object[]{item.Name,item.Altitude,item.Frame};
        }
        Need(upper>=0 && lower==upper+1 && rows[upper].Frame==rows[lower].Frame);
        return result;
    }
#if D01_EXTEND_GUEST
    [DllImport("fltLib.dll",CharSet=CharSet.Unicode,ExactSpelling=true)]
    private static extern int FilterVolumeInstanceFindFirst(string name,int kind,[Out]byte[] b,int n,out int got,out IntPtr search);
    [DllImport("fltLib.dll",ExactSpelling=true)]
    private static extern int FilterVolumeInstanceFindNext(IntPtr search,int kind,[Out]byte[] b,int n,out int got);
    [DllImport("fltLib.dll",ExactSpelling=true)]
    private static extern int FilterVolumeInstanceFindClose(IntPtr search);
    private static void Collect(string device,bool after,List<Item> rows) {
        Need(Environment.Is64BitProcess && Environment.MachineName=="P04-L2-TEST");
        byte[] data=new byte[8192];
        int got;
        IntPtr search;
        int result=FilterVolumeInstanceFindFirst(device,3,data,data.Length,out got,out search);
        Need(result==0 && search!=IntPtr.Zero && search!=new IntPtr(-1));
        try {
            while(result==0){
                Need(rows.Count<128);
                rows.Add(Decode(data,got,device));
                Array.Clear(data,0,data.Length);
                result=FilterVolumeInstanceFindNext(search,3,data,data.Length,out got);
            }
            Need(result==unchecked((int)0x80070103)); // HRESULT_FROM_WIN32(ERROR_NO_MORE_ITEMS)
        }finally{Need(FilterVolumeInstanceFindClose(search)==0);}
    }
#elif D01_EXTEND_FAKE
    private static void Collect(string device,bool after,List<Item> rows){
        var mode=Environment.GetCommandLineArgs()[1];
        Action<string,string,string,int> put=(name,instance,level,frame)=>{
            var b=new byte[1024];
            b[4]=1; b[12]=(byte)frame; b[16]=2;
            int p=40, i=20;
            foreach(var value in new[]{instance,level,mode=="remote"?"other":device,name}){
                byte[] z=Encoding.Unicode.GetBytes(value);
                BitConverter.GetBytes((ushort)z.Length).CopyTo(b,i);
                BitConverter.GetBytes((ushort)p).CopyTo(b,i+2);
                z.CopyTo(b,p); p+=z.Length; i+=4;
            }
            rows.Add(Decode(b,mode=="truncated"?p-1:p,device));
        };
        put("d01witness","D01WitnessManual",mode=="wrongalt"?"226487.940":"226487.930",
            mode=="otherframe"?1:0);
        put("Other","Synthetic",mode=="middle"?"226487.9305":"300000",0);
        put("D01VETO","D01Manual","226487.931",0);
        if(mode=="duplicate")put("D01Veto","D01Manual","226487.931",0);
        if(after && mode=="stackchanged")put("Late","Changed","250000",0);
    }
#else
#error Use only the explicit test or L2 build
#endif
}
