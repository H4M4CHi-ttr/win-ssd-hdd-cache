// Offline only. No StartTrace, ControlTrace or device APIs are called.
#include "session.hpp"
using namespace d01;

int main() {
    Properties p(disk);
    wcscpy_s(p.name,logger);
    wcscpy_s(p.path,trace_file);
    p.p.LogFileMode=EVENT_TRACE_SYSTEM_LOGGER_MODE|EVENT_TRACE_FILE_MODE_SEQUENTIAL;
    p.p.EnableFlags=flags;
    p.p.MaximumFileSize=trace_mib;
    p.p.Wnode.ClientContext=1;
    Ownership o{disk,71,4567};
    if(!ours(o,p)){puts("not recognized");return 1;}
    for(int i=0;i<9;++i){
        auto q=p;
        auto owner=o;
        if(i==0)q.p.Wnode.Guid=file;
        if(i==1)++q.path[0];
        if(i==2)q.p.LoggerNameOffset=0;
        if(i==3)q.p.LoggerNameOffset=sizeof(q)+2;
        if(i==4)q.p.LogFileNameOffset=3;
        if(i==5)++q.name[2];
        if(i==6)owner.handle=0;
        if(i==7)q.p.LogFileNameOffset=sizeof(q)-2;
        if(i==8)owner.guid=q.p.Wnode.Guid=GUID{};
        if(ours(owner,q)){printf("accepted conflict %d\n",i);return 2;}
    }
    // Publishing the new trace handle may fail after StartTrace returns.
    auto lost=o;
    lost.handle=0;
    p.p.Wnode.HistoricalContext=71;
    if(!recover_identity(lost,p)||lost.handle!=71){puts("unrecoverable start gap");return 3;}
    p.p.EventsLost=1;
    if(healthy(p.p)||!ours(lost,p))return 4;
    lost.handle=0;p.p.Wnode.Guid=file;
    if(recover_identity(lost,p)||lost.handle)return 5;
    p.p.Wnode.Guid=disk;p.path[0]=L'X';
    if(recover_identity(lost,p)||lost.handle)return 6;
    // Same launch clock and a fresh per-operation acknowledgement.
    if(!timely(1000,1100,1125,1130,1000) ||
       timely(1000,3500,3501,3502,1000) ||
       timely(1000,1050,1055,1400,1000) ||
       timely(1000,1190,1180,1200,1000) ||
       timely(1000,1200,1250,1199,1000) ||
       timely(1000,1200,1250,1260,0))return 7;
    {
        StartSlot busy,timeout;
        if(!busy.acquire(false)||timeout.acquire(true)){puts("returned while start may be pending");return 8;}
    }
    {
        StartSlot monitor;
        if(!monitor.acquire(true)||monitor.created)return 9;
    }
    StartSlot late;
    if(late.acquire(false))return 10;
    try{
        if(verified_release([]()->bool { throw std::runtime_error("marker read"); }))return 11;
    }catch(...){puts("unhandled marker read");return 12;}
    if(!verified_release([]{return true;})||verified_release([]{return false;}))return 13;
    puts("D01_SESSION_OWNERSHIP_PASS");
    return 0;
}
