// Single-use, non-default system session. Only a handle which this trial
// created and re-identified can be stopped. No name-only fallback.
#pragma once
#include "records.hpp"
#include <cwchar>
#include <utility>

namespace d01 {
inline constexpr wchar_t logger[]=L"WinCache-D01-Open-Observation";
inline constexpr wchar_t trace_file[]=LR"(C:\P04-Lab\one-io-run\open.etl)";
constexpr DWORD trace_mib=48;
constexpr U stop_limit_ms=12'000;
struct Properties {
    EVENT_TRACE_PROPERTIES p{};
    wchar_t name[1025]{},path[1025]{};
    explicit Properties(GUID guid={}){
        p.Wnode.BufferSize=sizeof(Properties);
        p.Wnode.Guid=guid;
        p.LoggerNameOffset=offsetof(Properties,name);
        p.LogFileNameOffset=offsetof(Properties,path);
    }
    bool same(ULONG offset,const wchar_t* expected)const{
        if(offset<sizeof(p)||offset>=sizeof(Properties)||offset%sizeof(wchar_t))return false;
        const auto n=(sizeof(Properties)-offset)/sizeof(wchar_t);
        const auto s=reinterpret_cast<const wchar_t*>(reinterpret_cast<const unsigned char*>(this)+offset);
        return wcsnlen_s(s,n)<n&&_wcsicmp(s,expected)==0;
    }
};
// Never remove this fence. A watchdog that wins before the actor makes
// every late CREATE_NEW fail, even after the watchdog itself has exited.
class StartSlot {
    HANDLE slot=INVALID_HANDLE_VALUE;
public:
    bool created=false;
    StartSlot()=default;
    StartSlot(const StartSlot&)=delete;
    StartSlot& operator=(const StartSlot&)=delete;
    bool acquire(bool monitor){
        if(slot!=INVALID_HANDLE_VALUE)return true;
        SetLastError(ERROR_SUCCESS);
        slot=CreateFileW(L"open.start",GENERIC_WRITE,0,nullptr,monitor?OPEN_ALWAYS:CREATE_NEW,
            FILE_ATTRIBUTE_NORMAL|FILE_FLAG_OPEN_REPARSE_POINT,nullptr);
        const auto error=GetLastError();
        if(slot==INVALID_HANDLE_VALUE)return false;
        created=!monitor||error!=ERROR_ALREADY_EXISTS;
        return true;
    }
    ~StartSlot(){if(slot!=INVALID_HANDLE_VALUE)CloseHandle(slot);}
};
struct Ownership {
    GUID guid{};
    TRACEHANDLE handle{};
    U until{};
};
static_assert(sizeof(Ownership)==32);
// A read fault revokes further work. It is not evidence of a stop.
template<class Read> bool verified_release(Read read) noexcept {
    try {return read();} catch(...) {return false;}
}
inline bool ours(const Ownership& o,const Properties& q) {
    return o.handle && o.handle!=INVALID_PROCESSTRACE_HANDLE && o.guid!=GUID{} &&
        o.guid==q.p.Wnode.Guid && q.same(q.p.LoggerNameOffset,logger) &&
        q.same(q.p.LogFileNameOffset,trace_file);
}
// Learn a missing handle by *query* only. Never stop by instance name.
// Both this check and the handle query before stop must match the intent
// already held by the separate watchdog before StartTrace was called.
inline bool recover_identity(Ownership& o,const Properties& result) {
    auto candidate=o;
    candidate.handle=result.p.Wnode.HistoricalContext;
    if((o.handle&&o.handle!=candidate.handle)||!ours(candidate,result))return false;
    o=candidate;
    return true;
}
inline bool timely(U launch,U asked,U ack,U now,U qpf) {
    return qpf>=1000&&qpf<=10'000'000'000ULL&&launch!=0&&launch<=asked&&asked<=ack&&ack<=now
        &&now-launch<qpf*5/2&&now-asked<qpf/4;
}
inline bool sequential_system(DWORD mode){
    constexpr DWORD wanted=EVENT_TRACE_SYSTEM_LOGGER_MODE|EVENT_TRACE_FILE_MODE_SEQUENTIAL;
    constexpr DWORD mask=wanted|EVENT_TRACE_FILE_MODE_CIRCULAR|
                         EVENT_TRACE_FILE_MODE_APPEND|EVENT_TRACE_FILE_MODE_NEWFILE;
    static_assert(mask==0x0200000f);
    return (mode&mask)==wanted;
}
inline bool healthy(const EVENT_TRACE_PROPERTIES& q) {
    return sequential_system(q.LogFileMode) &&
        q.MaximumFileSize==trace_mib && (q.EnableFlags&flags)==flags &&
        !q.EventsLost&&!q.LogBuffersLost&&!q.RealTimeBuffersLost;
}
// Separate the right to clean up from the conditions for observing.
// Buffer loss or exhausted capacity still require an owned stop.
inline bool query_owner(const Ownership& o,Properties& q) {
    if(!o.handle||o.handle==INVALID_PROCESSTRACE_HANDLE)return false;
    return ControlTraceW(o.handle,nullptr,&q.p,EVENT_TRACE_CONTROL_QUERY)==ERROR_SUCCESS&&ours(o,q);
}
inline bool stop_owned(const Ownership& o,Properties& closed,Properties* snapshot=nullptr) {
    Properties q;
    if(!query_owner(o,q))return false;
    if(snapshot)*snapshot=q;
    return ControlTraceW(o.handle,nullptr,&closed.p,EVENT_TRACE_CONTROL_STOP)==ERROR_SUCCESS;
}
// STOP can return zero EnableFlags for a retired session. Preserve that
// reply separately from the last successful same-handle ownership query.
inline Row stop_row(const Ownership& o,U elapsed,const EVENT_TRACE_PROPERTIES& before,
                    const EVENT_TRACE_PROPERTIES& after){
    Row row{0xd011,2,elapsed,after.EventsLost,after.LogBuffersLost,after.RealTimeBuffersLost,
            after.BuffersWritten,after.EnableFlags,after.MaximumFileSize,after.LogFileMode,
            0,0,before.EnableFlags,before.MaximumFileSize,before.LogFileMode,healthy(before)?1u:0u};
    std::memcpy(&row[10],&o.guid,16);
    return row;
}
inline bool finish_ok(const EVENT_TRACE_PROPERTIES& before,const EVENT_TRACE_PROPERTIES& after){
    return healthy(before) && (!after.EnableFlags||after.EnableFlags==before.EnableFlags) &&
        after.MaximumFileSize==trace_mib && sequential_system(after.LogFileMode) &&
        !after.EventsLost&&!after.LogBuffersLost&&!after.RealTimeBuffersLost&&after.BuffersWritten>0;
}
inline bool active(const Ownership& o){
    Properties q;
    return GetTickCount64()<o.until && query_owner(o,q)&&healthy(q.p);
}
}
