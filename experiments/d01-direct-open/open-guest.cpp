// Experimental L2-only issuer. There is no install, registration, target
// selection by path, media preparation, or disk write entry point.
#include "target.hpp"
#include "session.hpp"
#include <utility>
#include <optional>
#include <io.h>
#include <fcntl.h>

namespace {
using namespace d01;
constexpr wchar_t program[]=LR"(C:\P04-Lab\one-io-run\open-guest.exe)";
constexpr wchar_t collector[]=LR"(C:\P04-Lab\one-io-run\collector.exe)";
void scope() {
    wchar_t name[512]{};DWORD size=512;
    check(GetComputerNameW(name,&size)&&!_wcsicmp(name,L"P04-L2-TEST"),"guest");
    check(GetModuleFileNameW(nullptr,name,512)==wcslen(program)&&!_wcsicmp(name,program),"program");
    check(GetCurrentDirectoryW(512,name)==wcslen(root)&&!_wcsicmp(name,root),"directory");
    for(const auto p:{LR"(C:\P04-Lab)",root,program,collector}){
        DWORD a=GetFileAttributesW(p);
        check(a!=INVALID_FILE_ATTRIBUTES&&!(a&FILE_ATTRIBUTE_REPARSE_POINT),"local paths");
    }
}
bool exists(const wchar_t* path){
    const auto a=GetFileAttributesW(path);
    if(a==INVALID_FILE_ATTRIBUTES){
        check(GetLastError()==ERROR_FILE_NOT_FOUND,"stat");
        return false;
    }
    check(!(a&(FILE_ATTRIBUTE_REPARSE_POINT|FILE_ATTRIBUTE_DIRECTORY)),"invalid file");
    return true;
}
template<typename T>
void save(const wchar_t* path,const T& data){
    const auto unsealed=std::wstring(path)+L".pending";
    {
        Unique out;
        out.h=CreateFileW(unsealed.c_str(),GENERIC_WRITE,0,nullptr,CREATE_NEW,FILE_ATTRIBUTE_NORMAL,nullptr);
        check(out.valid(),"exclusive receipt");
        DWORD n{};
        check(WriteFile(out.h,&data,sizeof(data),&n,nullptr)&&n==sizeof(data)&&FlushFileBuffers(out.h),"receipt");
    }
    check(MoveFileExW(unsealed.c_str(),path,MOVEFILE_WRITE_THROUGH)!=FALSE,"seal receipt");
}
template<typename T>
T take(const wchar_t* path){
    check(exists(path),"receipt missing");
    Unique in;
    in.h=CreateFileW(path,GENERIC_READ,FILE_SHARE_READ,nullptr,OPEN_EXISTING,
        FILE_ATTRIBUTE_NORMAL|FILE_FLAG_OPEN_REPARSE_POINT,nullptr);
    T data{};DWORD n{};LARGE_INTEGER length{};
    check(in.valid()&&GetFileSizeEx(in.h,&length)&&length.QuadPart==sizeof(T)&&
          ReadFile(in.h,&data,sizeof(T),&n,nullptr)&&n==sizeof(data),"receipt length");
    return data;
}
void open_process(Unique& p,DWORD pid,const wchar_t* expected) {
    p.h=OpenProcess(SYNCHRONIZE|PROCESS_QUERY_LIMITED_INFORMATION,FALSE,pid);
    wchar_t text[512]{};DWORD length=512;
    check(p.valid()&&QueryFullProcessImageNameW(p.h,0,text,&length)&&!_wcsicmp(text,expected)&&
          WaitForSingleObject(p.h,0)==WAIT_TIMEOUT,"supervisor identity");
}
void random_guid(GUID& id){
    check(!EventActivityIdControl(EVENT_ACTIVITY_CTRL_CREATE_ID,&id)&&id!=GUID{},"activity");
}
struct Activity {
    GUID old{};
    Activity(){
        random_guid(old);
        check(!EventActivityIdControl(EVENT_ACTIVITY_CTRL_GET_SET_ID,&old),"activity begin");
    }
    ~Activity(){EventActivityIdControl(EVENT_ACTIVITY_CTRL_SET_ID,&old);}
};
U tick(){
    LARGE_INTEGER t{};
    check(QueryPerformanceCounter(&t)&&t.QuadPart>0,"QPC");
    return static_cast<U>(t.QuadPart);
}
struct Admission {
    DWORD tag,disk,os,ordinal;
    GUID nonce;
};
struct Arm { GUID nonce;U deadline,pid; };
static_assert(sizeof(Admission)==32 && sizeof(Arm)==32);
Admission ticket(){
    auto a=take<Admission>(L"open.admit");
    check(a.tag==0xd012 && a.disk==1 && a.os==0 && a.ordinal==1 &&
        a.nonce!=GUID{}&&a.nonce!=SystemTraceControlGuid,"missing lab preflight");
    return a;
}
struct Lease {
    Ownership owner{};
    REGHANDLE events{};
    bool started=false;
    U since{};
    Unique watchdog;
    void start(GUID nonce){
        check(!exists(trace_file)&&!exists(L"open.owner")&&!exists(L"open.stopped")&&
              !exists(L"open.expired"),"stale trial");
        const auto arm=take<Arm>(L"open.watching");
        since=GetTickCount64();
        check(arm.nonce==nonce&&arm.pid>0&&arm.pid<=MAXDWORD&&arm.deadline>since+3000
              &&arm.deadline<=since+stop_limit_ms,"unmatched watchdog");
        open_process(watchdog,static_cast<DWORD>(arm.pid),program);
        owner.guid=nonce;
        owner.until=arm.deadline;
        Properties p(owner.guid);
        p.p.Wnode.ClientContext=1;
        p.p.Wnode.Flags=WNODE_FLAG_TRACED_GUID;
        p.p.LogFileMode=EVENT_TRACE_SYSTEM_LOGGER_MODE | EVENT_TRACE_FILE_MODE_SEQUENTIAL;
        p.p.MaximumFileSize=trace_mib;
        p.p.BufferSize=64;
        p.p.MinimumBuffers=64;
        p.p.MaximumBuffers=96;
        p.p.EnableFlags=flags;
        wcscpy_s(p.path,trace_file);
        {
            StartSlot interlock;
            check(interlock.acquire(false) && !exists(L"open.expired") &&
                !exists(L"open.abort") && WaitForSingleObject(watchdog.h,0)==WAIT_TIMEOUT
                && GetTickCount64()<arm.deadline, "revoked before start");
            const auto rc=StartTraceW(&owner.handle,logger,&p.p);
            if(rc!=ERROR_SUCCESS){
                Row failed{0xd013,1,rc};
                std::memcpy(&failed[4],&nonce,16);
                save(L"open.notstarted",failed);
                throw std::runtime_error("session start failed");
            }
            started=true;
        }
        // No post-start transfer of a trace handle to the watchdog.
        verify();
        check(!EventRegister(&provider,nullptr,nullptr,&events),"provider");
        check(!EnableTraceEx2(owner.handle,&provider,EVENT_CONTROL_CODE_ENABLE_PROVIDER,
            TRACE_LEVEL_INFORMATION,1,0,1000,nullptr)&&EventProviderEnabled(events,TRACE_LEVEL_INFORMATION,1),
            "marker enable");
    }
    void verify()const{
        check(started&&WaitForSingleObject(watchdog.h,0)==WAIT_TIMEOUT&&
            !exists(L"open.expired")&&!exists(L"open.abort")&&active(owner),"trace supervision");
    }
    void finish() {
        if(events){EventUnregister(events);events=0;}
        if(!started)return;
        Properties p;
        check(stop_owned(owner,p),"owned stop unavailable");
        started=false;
        const U elapsed=GetTickCount64()-since;
        Row ended{0xd011,1,elapsed,p.p.EventsLost,p.p.LogBuffersLost,p.p.RealTimeBuffersLost,
            p.p.BuffersWritten,p.p.EnableFlags,p.p.MaximumFileSize,p.p.LogFileMode};
        std::memcpy(&ended[10],&owner.guid,16);
        save(L"open.stopped",ended);
        check(elapsed<stop_limit_ms&&p.p.EventsLost==0&&p.p.LogBuffersLost==0&&
            p.p.RealTimeBuffersLost==0&&p.p.BuffersWritten>0,"trace stop incomplete");
    }
    ~Lease() {
        try {finish();}catch(...) { /* independent owner check remains armed */ }
    }
};
int watch(){
    const auto a=ticket();
    const U deadline=GetTickCount64()+stop_limit_ms;
    // Commit to one non-default session before the actor can call
    // StartTrace. The actor may die before its first post-start instruction.
    save(L"open.watching",Arm{a.nonce,deadline,GetCurrentProcessId()});
    if(verified_release([&] {
        while(GetTickCount64()<deadline&&!exists(L"open.abort")){
            if(exists(L"open.stopped")){
                const auto end=take<Row>(L"open.stopped");
                return end[0]==0xd011&&end[1]==1&&!std::memcmp(&end[10],&a.nonce,16);
            }
            Sleep(25);
        }
        return false;
    }))return 0;
    // Close the pre-start gap. While the actor may still be in StartTrace,
    // recheck the session even if the actor has not released its slot yet.
    // The separately armed L1 deadline also covers a stalled L2 process.
    StartSlot interlock;
    for(;;){
        const bool secured=interlock.acquire(true);
        Ownership own{a.nonce,0,deadline};
        Properties state,closed;
        const auto found=ControlTraceW(0,logger,&state.p,EVENT_TRACE_CONTROL_QUERY);
        const bool stopped=found==ERROR_SUCCESS && recover_identity(own,state) && stop_owned(own,closed);
        if(secured||stopped){
            Row result{0xd014,1,stopped?1u:0u,found,closed.p.EventsLost,closed.p.LogBuffersLost,
                interlock.created?1u:0u};
            std::memcpy(&result[8],&a.nonce,16);
            save(L"open.expired",result);
            return stopped?4:5;
        }
        Sleep(25);
    }
}
template<typename T> T receive(){
    T cmd{};DWORD got=0;
    HANDLE in=GetStdHandle(STD_INPUT_HANDLE);
    check(GetFileType(in)==FILE_TYPE_PIPE,"begin input");
    while(got<sizeof(cmd)){
        DWORD n{};
        check(ReadFile(in,reinterpret_cast<unsigned char*>(&cmd)+got,
              static_cast<DWORD>(sizeof(cmd))-got,&n,nullptr)&&n,"approval truncated");
        got+=n;
    }
    return cmd;
}
// Exactly one clean prefix followed by collector PID, launch QPC and
// the ticket nonce. The bridge samples StillOpen for every subsequent gate.
struct Go {unsigned char bytes[208];U pid,launch;GUID nonce;};
static_assert(sizeof(Go)==240);
U accept_begin(Unique& child,U& launch,GUID bound){
    const auto cmd=receive<Go>();
    unsigned char expected[208]{};
    std::memcpy(expected,"WCHP04AR",8);std::memcpy(expected+64,"WCHP04RS",8);
    for(int i:{8,16,40,72,92,104,112,120,124})expected[i]=1;
    expected[12]=64;expected[20]=expected[76]=expected[80]=144;
    expected[24]=expected[84]=96;expected[49]=expected[53]=16;expected[136]=7;
    U session{};
    std::memcpy(&session,cmd.bytes+32,sizeof(session));
    std::memcpy(expected+32,&session,8);std::memcpy(expected+96,&session,8);
    check(session!=0&&!std::memcmp(cmd.bytes,expected,sizeof(expected))&&cmd.nonce==bound&&
       cmd.pid>0&&cmd.pid<=MAXDWORD,"unclean begin");
    open_process(child,static_cast<DWORD>(cmd.pid),collector);
    launch=cmd.launch;
    return session;
}
struct Issuer:Handles {
    using Handles::Handles;
    Unique child;
    Lease lease;
    std::array<Row,transcript_size> records{};
    U session{},started{},asks{};
    size_t used{};
    std::optional<Activity> action;
    U frequency()const {
        LARGE_INTEGER f{};
        check(QueryPerformanceFrequency(&f)&&f.QuadPart>0,"frequency");
        return static_cast<U>(f.QuadPart);
    }
    void permit(){
        lease.verify();
        stable();
        const U sent=tick();
        ++asks;
        check(std::printf("D01_PERMIT %llu\n",asks)>0&&!std::fflush(stdout),"permit request");
        const auto ack=receive<std::array<U,2>>();
        const U received=tick();
        lease.verify();
        stable();
        const auto consumer=WaitForSingleObject(child.h,0);
        const auto guard_state=WaitForSingleObject(lease.watchdog.h,0);
        const U now_ms=GetTickCount64(),qpf=frequency(),verified=tick();
        if(ack[0]!=asks||consumer!=WAIT_TIMEOUT||guard_state!=WAIT_TIMEOUT||now_ms>=lease.owner.until||
           ack[1]>received||received>verified||!timely(started,sent,ack[1],verified,qpf)){
            // No nonce, handles or raw device identity. A timeout, clock
            // ordering failure and retired process must remain distinct.
            std::fprintf(stderr,"D01_PERMIT_HELD step=%llu index_ok=%u collector_wait=%lu watch_wait=%lu deadline_ok=%u "
                "qpf=%llu launch=%llu ask=%llu ack=%llu received=%llu checked=%llu\n",
                asks,static_cast<unsigned>(ack[0]==asks),consumer,guard_state,
                static_cast<unsigned>(now_ms<lease.owner.until),qpf,started,sent,ack[1],received,verified);
            throw std::runtime_error("permit rejected");
        }
    }
    void record(Route alias,Step step,U a=0,U b=0,U c=0,U d=0,U e=0) {
        check(used<records.size(),"actor capacity");
        if(step==opening||step==querying||step==copying||step==closing||step==releasing)action.emplace();
        Row r{mark,tick(),GetCurrentProcessId(),GetCurrentThreadId(),0,0,session,used+1,
            static_cast<U>(alias),static_cast<U>(step),a,b,c,d,e};
        std::memcpy(&r[4],&lease.owner.guid,16);
        records[used++]=r;
        EVENT_DESCRIPTOR ev{1,1,0,TRACE_LEVEL_INFORMATION,0,0,1};
        EVENT_DATA_DESCRIPTOR desc{};
        EventDataDescCreate(&desc,r.data(),sizeof(r));
        check(!EventWrite(lease.events,&ev,1,&desc),"marker");
        if(step==opened||step==queried||step==copied||step==closed||step==released)action.reset();
    }
    void go(const Binding b,GUID nonce) {
        const auto widths=prepare(b);
        lease.start(nonce);
        lease.verify();
        check(std::printf("D01_OPEN_READY %u %u\n",widths.interface_bytes,widths.numbered_bytes)>0&&
              !std::fflush(stdout),"ready signal");
        session=accept_begin(child,started,nonce);
        try{
            observe(*this,b);
            check(used==records.size()&&asks==11,"short actor report");
            lease.verify();
        }catch(...){
            // Retain sealed earlier operations even when a later open
            // failed. This path never produces the final success receipt.
            try { save(L"open.incomplete",records); }catch(...) {}
            try { lease.finish(); }catch(...) {}
            throw;
        }
        save(L"open.issuer",records);
        lease.finish();
        check(WaitForSingleObject(child.h,6500)==WAIT_OBJECT_0,"collector still active");
        DWORD status{};
        check(GetExitCodeProcess(child.h,&status)&&status==4,"collector exit");
        recheck(b,true);
        check(close(guard).ok,"guard release");
        instance.finish();
        Row post{0xd012,1,session,used};
        std::memcpy(&post[4],&lease.owner.guid,16);
        save(L"open.final",post);
    }
};
}
int wmain(int argc,wchar_t** argv){
    if(argc!=2)return 2;
    try{
        scope();
        if(!std::wcscmp(argv[1],L"--watch"))return watch();
        check(!std::wcscmp(argv[1],L"--one-lab-window"),"arguments");
        save(L"open.entered",GetCurrentProcessId());
        const auto grant=ticket();
        Issuer issuer;
        issuer.go(Binding{grant.disk,grant.os,grant.ordinal},grant.nonce);
        return 0;
    }catch(const std::runtime_error& known){
        // All throwing checks use fixed categories, never target strings.
        std::fprintf(stderr,"D01_OPEN_HELD phase=%s win32_detail=%lu\n",known.what(),GetLastError());
        return 4;
    }catch(...){
        std::fputs("D01_OPEN_HELD internal\n",stderr);
        return 4;
    }
}
