// Narrow receipt for the #114 issuer. No grant, adjustment, name or token export.
#if D01_GUEST_TOKEN == D01_TOKEN_TEST
#error Select exactly one token sampler build
#endif
using System;
#if D01_GUEST_TOKEN
using System.Runtime.InteropServices;
using System.Diagnostics;
#endif

public sealed class UnloadToken {
    // x64 Windows TOKEN_PRIVILEGES: DWORD count, count x { LUID, DWORD }.
    internal static string Inspect(byte[] bytes, int used, long wanted) {
        if (!BitConverter.IsLittleEndian || bytes==null || used<4 || used>bytes.Length ||
            (used-4)%12!=0 || BitConverter.ToUInt32(bytes,0)!=(uint)((used-4)/12))
            return "unknown";
        string state="absent";
        for (int i=4;i<used;i+=12) {
            if (BitConverter.ToInt64(bytes,i)!=wanted) continue;
            uint flags=BitConverter.ToUInt32(bytes,i+8);
            if (state!="absent" || (flags & ~0x80000003u)!=0) return "unknown";
            state=(flags & 2)!=0 ? "enabled" : "disabled";
        }
        return state;
    }
    internal static bool ProcessFallback(int error) { return error==1008; } // ERROR_NO_TOKEN

#if D01_GUEST_TOKEN
    [DllImport("kernel32.dll")] static extern IntPtr GetCurrentThread();
    [DllImport("kernel32.dll")] static extern IntPtr GetCurrentProcess();
    [DllImport("kernel32.dll")] static extern uint GetCurrentProcessId();
    [DllImport("kernel32.dll")] static extern uint GetCurrentThreadId();
    [DllImport("kernel32.dll", SetLastError=true)] static extern bool CloseHandle(IntPtr token);
    [DllImport("advapi32.dll", SetLastError=true)]
    static extern bool OpenThreadToken(IntPtr thread, uint access, bool asSelf, out IntPtr token);
    [DllImport("advapi32.dll", SetLastError=true)]
    static extern bool OpenProcessToken(IntPtr process, uint access, out IntPtr token);
    [DllImport("advapi32.dll", SetLastError=true, ExactSpelling=true, CharSet=CharSet.Unicode)]
    static extern bool LookupPrivilegeValueW(string host, string name, out long luid);
    [DllImport("advapi32.dll", SetLastError=true)]
    static extern bool GetTokenInformation(IntPtr token, int kind, [Out] byte[] bytes,
                                           int length, out int used);
    public readonly uint Pid=GetCurrentProcessId(), Tid=GetCurrentThreadId();
    public readonly long Sample=Stopwatch.GetTimestamp();
    public readonly string Source, State="unknown";
    public readonly int Error;
    public UnloadToken() {
        const int query=8;
        IntPtr token;
        Source="thread";
        // asSelf only controls the access check for opening this thread's token.
        if (!OpenThreadToken(GetCurrentThread(),query,true,out token)) {
            int error=Marshal.GetLastWin32Error();
            if (!ProcessFallback(error)) { Error=error; return; }
            Source="process";
            if (!OpenProcessToken(GetCurrentProcess(),query,out token)) {
                Error=Marshal.GetLastWin32Error(); return;
            }
        }
        try {
            long luid;
            int used;
            byte[] bytes=new byte[16384];
            if (!LookupPrivilegeValueW(null,"SeLoadDriverPrivilege",out luid) ||
                !GetTokenInformation(token,3,bytes,bytes.Length,out used)) {
                Error=Marshal.GetLastWin32Error(); return;
            }
            State=Inspect(bytes,used,luid);
        } finally {
            if (!CloseHandle(token)) { Error=Marshal.GetLastWin32Error(); State="unknown"; }
        }
    }
#endif
}
