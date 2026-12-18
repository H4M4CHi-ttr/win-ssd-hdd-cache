// Synthetic TOKEN_PRIVILEGES buffers. Never loads a native sampler.
#if !D01_TOKEN_TEST || D01_GUEST_TOKEN
#error Test only
#endif
using System;

static class UnloadTokenTest {
    static void Check(bool ok) {
        if (!ok) throw new Exception("wrong token diagnosis");
    }
    static void Main() {
        var b = new byte[28];
        b[0]=2;
        b[4]=10;
        b[12]=2;
        b[16]=11;
        b[24]=1;
        Check(UnloadToken.Inspect(b,28,11)=="disabled");
        Check(UnloadToken.Inspect(b,28,10)=="enabled");
        Check(UnloadToken.Inspect(b,28,12)=="absent");
        Check(UnloadToken.Inspect(b,27,11)=="unknown");
        Check(UnloadToken.Inspect(b,29,11)=="unknown");
        Check(UnloadToken.Inspect(null,0,11)=="unknown");
        b[24]=4;
        Check(UnloadToken.Inspect(b,28,11)=="unknown");
        b[24]=2;
        b[27]=128; // USED_FOR_ACCESS is not itself ENABLED
        Check(UnloadToken.Inspect(b,28,11)=="enabled");
        b[16]=10;
        Check(UnloadToken.Inspect(b,28,10)=="unknown");
        b[0]=255;
        Check(UnloadToken.Inspect(b,28,11)=="unknown");
        Check(UnloadToken.ProcessFallback(1008));
        Check(!UnloadToken.ProcessFallback(5) && !UnloadToken.ProcessFallback(0));
        Console.WriteLine("D01 token: synthetic buffers and no-token fallback only");
    }
}
