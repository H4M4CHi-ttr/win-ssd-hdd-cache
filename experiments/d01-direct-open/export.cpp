// Read a saved, access-restricted ETL. This executable does not start,
// update or stop sessions. A completed export is not evidence of passage.
#include "view.hpp"
#include <memory>

namespace {
using namespace d01;
struct Reader { View view; bool failure{}; ULONG buffers{}; };
ULONG WINAPI buffer(EVENT_TRACE_LOGFILEW* log) noexcept {
    auto* state=static_cast<Reader*>(log->Context);
    if(!state || state->failure)return FALSE;
    ++state->buffers;
    return TRUE;
}
void WINAPI on_event(EVENT_RECORD* event) noexcept {
    auto* state=static_cast<Reader*>(event->UserContext);
    if(!state||state->failure)return;
    try { state->view.accept(*event); }
    catch(...){ state->failure=true; }
}
int export_trace() {
    wchar_t original[]=L"open.etl";
    const HANDLE input=CreateFileW(original,GENERIC_READ,FILE_SHARE_READ,nullptr,OPEN_EXISTING,
        FILE_ATTRIBUTE_NORMAL|FILE_FLAG_OPEN_REPARSE_POINT,nullptr);
    check(input!=INVALID_HANDLE_VALUE,"input");
    BY_HANDLE_FILE_INFORMATION info{};
    check(GetFileType(input)==FILE_TYPE_DISK && GetFileInformationByHandle(input,&info) &&
       !(info.dwFileAttributes&(FILE_ATTRIBUTE_REPARSE_POINT|FILE_ATTRIBUTE_DIRECTORY)) &&
       !info.nFileSizeHigh&&info.nFileSizeLow>0&&info.nFileSizeLow<=64u*1024*1024,"file scope");
    EVENT_TRACE_LOGFILEW cfg{};
    Reader state{};
    cfg.LogFileName=original;
    cfg.Context=&state;
    cfg.ProcessTraceMode=PROCESS_TRACE_MODE_RAW_TIMESTAMP|PROCESS_TRACE_MODE_EVENT_RECORD;
    cfg.EventRecordCallback=on_event;
    cfg.BufferCallback=buffer;
    TRACEHANDLE stream=OpenTraceW(&cfg);
    check(stream!=INVALID_PROCESSTRACE_HANDLE,"open trace");
    const auto rc=ProcessTrace(&stream,1,nullptr,nullptr);
    const auto close=CloseTrace(stream);
    check(CloseHandle(input)!=FALSE,"close input");
    check(rc==ERROR_SUCCESS&&close==ERROR_SUCCESS&&!state.failure,"incomplete trace");
    auto& v=state.view;
    const auto& h=cfg.LogfileHeader;
    Row seal{trailer,1,static_cast<U>(h.PerfFreq.QuadPart),h.PointerSize,
        h.ReservedFlags,h.EventsLost,h.BuffersLost,h.BuffersWritten,state.buffers,v.rows.size(),
        v.malformed,v.marks,v.images,v.p04_loads,v.p04_unloads,info.nFileSizeLow};
    FILE* dest=nullptr;
    check(!_wfopen_s(&dest,L"open.events",L"wbx")&&dest,"output exists");
    const bool ok=std::fwrite(v.rows.data(),sizeof(Row),v.rows.size(),dest)==v.rows.size() &&
        std::fwrite(&seal,sizeof(seal),1,dest)==1;
    check(!std::fclose(dest)&&ok,"output");
    std::printf("D01_ETL rows=%zu invalid=%u marks=%u images=%u p04=%u removed=%u clock=%lu width=%lu lost=%lu/%lu buffers=%lu/%lu\n",
        v.rows.size(),v.malformed,v.marks,v.images,v.p04_loads,v.p04_unloads,
        h.ReservedFlags,h.PointerSize,h.EventsLost,h.BuffersLost,state.buffers,h.BuffersWritten);
    return v.malformed==0&&h.EventsLost==0&&h.BuffersLost==0&&v.marks>0?0:4;
}
}
int main(int argc,char**) {
    if(argc!=1)return 2;
    try {return export_trace();}
    catch(...){std::fprintf(stderr,"D01_ETL_INCOMPLETE error=%lu\n",GetLastError());return 2;}
}
