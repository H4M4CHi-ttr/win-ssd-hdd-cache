// Offline only. No StartTrace, ControlTrace or device APIs are called.
#include "records.hpp"
namespace {
unsigned queries,stops;
bool wrong_owner,loss;
ULONG offline_control(TRACEHANDLE handle,LPCWSTR name,EVENT_TRACE_PROPERTIES* p,ULONG op);
}
#define ControlTraceW offline_control
#include "session.hpp"
using namespace d01;
namespace {
ULONG offline_control(TRACEHANDLE handle,LPCWSTR name,EVENT_TRACE_PROPERTIES* p,ULONG op){
    if(handle!=71||name||!p)return ERROR_INVALID_PARAMETER;
    if(op==EVENT_TRACE_CONTROL_QUERY){
        ++queries;
        p->Wnode.Guid=wrong_owner?file:disk;
        auto b=reinterpret_cast<BYTE*>(p);
        wcscpy_s(reinterpret_cast<wchar_t*>(b+p->LoggerNameOffset),1025,logger);
        wcscpy_s(reinterpret_cast<wchar_t*>(b+p->LogFileNameOffset),1025,trace_file);
        p->EnableFlags=flags;
        p->LogBuffersLost=loss?1:0;
    }else if(op==EVENT_TRACE_CONTROL_STOP){
        ++stops;
        p->EnableFlags=0;
        p->BuffersWritten=90;
    }else return ERROR_INVALID_PARAMETER;
    p->LogFileMode=EVENT_TRACE_SYSTEM_LOGGER_MODE|EVENT_TRACE_FILE_MODE_SEQUENTIAL;
    p->MaximumFileSize=trace_mib;
    return ERROR_SUCCESS;
}
bool test_seal(const Ownership& o){
    Properties snapshot,retired;
    wrong_owner=true;
    if(stop_owned(o,retired,&snapshot)||queries!=1||stops)return false;
    wrong_owner=false;
    loss=true;
    if(!stop_owned(o,retired,&snapshot)||queries!=2||stops!=1||
        finish_ok(snapshot.p,retired.p)||stop_row(o,1031,snapshot.p,retired.p)[15])return false;
    loss=false;
    Properties live,closed;
    if(!stop_owned(o,closed,&live)||queries!=3||stops!=2||!finish_ok(live.p,closed.p))return false;
    const auto seal=stop_row(o,1031,live.p,closed.p);
    if(seal[0]!=0xd011||seal[1]!=2||seal[2]!=1031||seal[6]!=90||seal[7]!=0||
       seal[8]!=trace_mib||seal[9]!=closed.p.LogFileMode||std::memcmp(&seal[10],&o.guid,16)||
       seal[12]!=flags||seal[13]!=trace_mib||seal[14]!=live.p.LogFileMode||seal[15]!=1)return false;
    closed.p.EnableFlags=flags;
    if(!finish_ok(live.p,closed.p))return false;
    for(DWORD extra:{EVENT_TRACE_FILE_MODE_APPEND,EVENT_TRACE_FILE_MODE_NEWFILE,
                     EVENT_TRACE_FILE_MODE_CIRCULAR}){
        auto invalid=live.p;
        invalid.LogFileMode|=extra;
        if(healthy(invalid)||finish_ok(invalid,closed.p))return false;
        invalid=closed.p;
        invalid.LogFileMode|=extra;
        if(finish_ok(live.p,invalid))return false;
    }
    closed.p.EnableFlags=flags|2;
    if(finish_ok(live.p,closed.p))return false;
    closed.p.EnableFlags=0;
    live.p.EnableFlags=0;
    return !finish_ok(live.p,closed.p);
}
}

int main() {
    Properties p(disk);
    wcscpy_s(p.name,logger);
    wcscpy_s(p.path,trace_file);
    p.p.LogFileMode=EVENT_TRACE_SYSTEM_LOGGER_MODE|EVENT_TRACE_FILE_MODE_SEQUENTIAL;
    p.p.EnableFlags=flags;
    p.p.MaximumFileSize=trace_mib;
    p.p.Wnode.ClientContext=1;
    Ownership o{disk,71,4567};
    if(!test_seal(o))return 14;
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
       timely(1000,1200,1250,1260,0)||
       !timely(1000,1200,1210,1449,1000)||
       timely(1000,1200,1210,1450,1000))return 7;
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
