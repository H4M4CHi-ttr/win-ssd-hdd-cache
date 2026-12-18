// Compile against .NET Framework 4.8. Uses memory and a synthetic clock.
using System;
using System.IO;
using D01Open;
class OfflineBridge {
    static byte[] Begin(){
        var b=new byte[208];
        Buffer.BlockCopy(System.Text.Encoding.ASCII.GetBytes("WCHP04AR"),0,b,0,8);
        Buffer.BlockCopy(System.Text.Encoding.ASCII.GetBytes("WCHP04RS"),0,b,64,8);
        foreach(int i in new int[]{8,16,40,72,92,104,112,120,124}) b[i]=1;
        b[32]=b[96]=42;b[12]=64;b[20]=b[76]=b[80]=144;
        b[24]=b[84]=96;b[49]=b[53]=16;b[136]=7;
        return b;
    }
    static void Need(bool ok){if(!ok)throw new Exception("D01_BRIDGE_ASSERT");}
    static long Run(int fail, int at) {
        var lines="";
        for(int i=1;i<=11;++i)lines+="D01_PERMIT "+(fail==1&&i==at?12:i)+"\r\n";
        var input=new StringReader(lines);
        var output=new MemoryStream();
        var prefix=Begin();
        if(fail==3)prefix[7]=0;
        bool returned=false;
        try{
            Bridge.Serve(input,output,prefix,5,1000,new Guid("1cc86da2-7fb3-403e-a00e-dcd64131da1e"),
                delegate{return !(fail==2&&output.Length>=240+(at-1)*16);},
                delegate{return fail==4?4100:1100;},1000);
            returned=true;
        }catch(InvalidOperationException){}
        Need(returned==(fail==0));
        if(returned){
            var b=output.ToArray();
            Need(b.Length==240+16*11&&BitConverter.ToUInt64(b,208)==5&&BitConverter.ToUInt64(b,216)==1000);
            Need(b[224]==0xa2 && b[239]==0x1e);
            for(int i=0;i<11;++i)Need(BitConverter.ToUInt64(b,240+16*i)==(ulong)i+1);
        }
        return output.Length;
    }
    public static int Main(){
        try{
            Run(0,0);
            for(int i=1;i<=11;++i){
                Need(Run(1,i)==240+16*(i-1));
                Need(Run(2,i)==240+16*(i-1));
            }
            Need(Run(3,1)==0&&Run(4,1)==0);
            Console.WriteLine("D01_BRIDGE_PASS");return 0;
        }catch(Exception ex){Console.WriteLine(ex.Message);return 2;}
    }
}
