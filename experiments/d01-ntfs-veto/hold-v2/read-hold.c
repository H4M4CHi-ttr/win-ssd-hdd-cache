/* Offline ETL consumer only; uses the SDK layout, never starts/enables a session. */
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <evntrace.h>
#include <evntcons.h>
#include <stdint.h>
#include <stddef.h>
#include <stdio.h>
#include <string.h>
#include <wchar.h>
static const GUID provider={0x16a3096c,0xf829,0x4c34,{0x9e,0x19,0x28,0x54,0xa4,0x87,0x2c,0xbe}};
typedef struct {
    uint64_t session,request;
    uint32_t paging,stack_flags;
} Scalar;
_Static_assert(sizeof(Scalar)==24 && offsetof(Scalar,paging)==16 &&
    offsetof(Scalar,stack_flags)==20,"write observation v1");
static const GUID veto={0x9c5fdaae,0x9bd4,0x44ac,{0x96,0xcd,0xf6,0xa4,0x73,0x8f,0x3d,0xb3}};
#ifdef D01_LAB_EXTEND
enum { GuardId = 4, GuardVersion = 1 };
typedef struct {
    uint64_t seq;
    uint32_t kind,minor,code,status,lost,declared;
} Guard;
_Static_assert(sizeof(Guard)==32 && offsetof(Guard,declared)==28,"extension v1");
#else
enum { GuardId = 3, GuardVersion = 2 };
typedef struct {
    uint64_t seq;
    uint32_t kind,minor,code,status,lost,cookie,bytes,reserved;
} Guard;
_Static_assert(sizeof(Guard)==40 && offsetof(Guard,status)==20,"hold event v2");
#endif
static unsigned seen,bad;
static void WINAPI consume(PEVENT_RECORD r)
{
    const EVENT_DESCRIPTOR *d=&r->EventHeader.EventDescriptor;
    if(!memcmp(&r->EventHeader.ProviderId,&veto,sizeof(veto))){
        Guard g;
        if(d->Id!=GuardId || d->Version!=GuardVersion || d->Opcode || d->Task || d->Channel ||
           d->Level!=4 || (d->Keyword & 0x0000ffffffffffffULL)!=1 ||
           !r->UserData || r->UserDataLength!=sizeof(g) || seen>=4096 ||
           r->EventHeader.TimeStamp.QuadPart<=0){bad=1;return;}
        memcpy(&g,r->UserData,sizeof(g));
#ifdef D01_LAB_EXTEND
        if (!g.seq || g.seq>1025 || !g.kind || g.kind>6 || g.lost || g.minor>255 ||
            (g.declared && (g.kind!=4 || g.code!=0x900f0))) { bad=1;return; }
        ++seen;
        printf("{\"id\":4,\"version\":1,\"size\":32,\"seq\":%llu,\"kind\":%u,"
               "\"minor\":%u,\"code\":%u,\"status\":%u,\"lost\":%u,\"declared\":%u,"
               "\"tick\":%llu,\"pid\":%lu,\"tid\":%lu}\n",
               g.seq,g.kind,g.minor,g.code,g.status,g.lost,g.declared,
               (uint64_t)r->EventHeader.TimeStamp.QuadPart,r->EventHeader.ProcessId,r->EventHeader.ThreadId);
#else
        if(g.seq==0 || g.seq>1025 || !g.kind || g.kind>15 || !g.cookie || g.cookie>0xffffff || g.reserved || g.lost || g.minor>255){bad=1;return;}
        ++seen;
        printf("{\"id\":3,\"version\":2,\"size\":40,\"seq\":%llu,\"kind\":%u,"
               "\"minor\":%u,\"code\":%u,\"status\":%u,\"cookie\":%u,\"bytes\":%u,\"tick\":%llu}\n",
               g.seq,g.kind,g.minor,g.code,g.status,g.cookie,g.bytes,(uint64_t)r->EventHeader.TimeStamp.QuadPart);
#endif
        return;
    }
    if(memcmp(&r->EventHeader.ProviderId,&provider,sizeof(provider)))return;
    if(d->Id!=2 || d->Version!=1 || d->Opcode || d->Task || d->Channel ||
       d->Level!=4 || (d->Keyword & 0x0000ffffffffffffULL)!=1 ||
       !r->UserData || r->UserDataLength!=sizeof(Scalar) || seen>=4096 ||
       r->EventHeader.TimeStamp.QuadPart<=0){bad=1;return;}
    Scalar v;
    memcpy(&v,r->UserData,sizeof(v));
    if(!v.session || !v.request || v.paging>1 || v.stack_flags>255){bad=1;return;}
    ++seen;
    printf("{\"id\":2,\"version\":1,\"size\":24,\"session\":%llu,\"request\":%llu,"
           "\"tick\":%llu,\"paging\":%u,\"stack_flags\":%u}\n",
           v.session,v.request,(uint64_t)r->EventHeader.TimeStamp.QuadPart,v.paging,v.stack_flags);
}
static int vectors(const wchar_t *name,int isGuard)
{
    /* Synthetic envelope solely for the deliberately selected vector mode. */
    FILE *f=NULL;
    if(_wfopen_s(&f,name,L"rb")!=0)return 9;
    EVENT_RECORD r={0};unsigned char v[40];size_t size=isGuard?sizeof(Guard):sizeof(Scalar);
    r.EventHeader.ProviderId=isGuard?veto:provider;
    r.EventHeader.EventDescriptor=(EVENT_DESCRIPTOR){2,1,0,4,0,0,1};
    if(isGuard){r.EventHeader.EventDescriptor.Id=GuardId;r.EventHeader.EventDescriptor.Version=GuardVersion;}
    r.EventHeader.TimeStamp.QuadPart=1;
    r.UserData=v;
    size_t n=0;
    while((n=fread(v,1,size,f))!=0) {
        r.UserDataLength=(USHORT)n;
        consume(&r);
        if(bad)break;
    }
    if(ferror(f))bad=1;
    fclose(f);
    return bad?4:seen?0:5;
}
int wmain(int argc,wchar_t **argv)
{
    if(argc==3 && !wcscmp(argv[1],L"--host-vectors"))return vectors(argv[2],0);
    if(argc==3 && !wcscmp(argv[1],L"--veto-vectors"))return vectors(argv[2],1);
    if(argc!=2)return 2;
    DWORD attr=GetFileAttributesW(argv[1]);
    if (attr==INVALID_FILE_ATTRIBUTES || (attr&(FILE_ATTRIBUTE_DIRECTORY|FILE_ATTRIBUTE_REPARSE_POINT))) return 2;
    EVENT_TRACE_LOGFILEW log={0};log.LogFileName=argv[1];log.ProcessTraceMode=PROCESS_TRACE_MODE_EVENT_RECORD|PROCESS_TRACE_MODE_RAW_TIMESTAMP;
    log.EventRecordCallback=consume;TRACEHANDLE handle=OpenTraceW(&log);
    if(handle==INVALID_PROCESSTRACE_HANDLE)return 3;
    if((log.LogfileHeader.ReservedFlags&3)!=1 || log.LogfileHeader.PerfFreq.QuadPart<=0){
        CloseTrace(handle);return 4;
    }
    printf("{\"clock\":1,\"frequency\":%llu}\n",(uint64_t)log.LogfileHeader.PerfFreq.QuadPart);
    ULONG rc=ProcessTrace(&handle,1,NULL,NULL);ULONG closed=CloseTrace(handle);
    fprintf(stderr,"process=%lu close=%lu eventsLost=%lu buffersLost=%lu seen=%u bad=%u\n",
            rc,closed,log.LogfileHeader.EventsLost,log.LogfileHeader.BuffersLost,seen,bad);
    if(rc || closed || log.LogfileHeader.EventsLost || log.LogfileHeader.BuffersLost || bad)return 4;
    return seen?0:5;
}
