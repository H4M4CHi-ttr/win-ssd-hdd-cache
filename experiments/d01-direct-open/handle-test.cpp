// The only resources in this test are two unnamed process-local events
// and one duplicate. No SetupDi enumeration, tracing or device access.
#include "records.hpp"
#include <cfgmgr32.h>

namespace {
struct FakeRegistry {
    int registered=0,removed=0,fail_at=0;
    bool interrupt=false;
    PCM_NOTIFY_CALLBACK callback{};
    PVOID context{};
    char opaque[2]{};
} directory;
CONFIGRET add_watch(PCM_NOTIFY_FILTER f,PVOID context,PCM_NOTIFY_CALLBACK notice,PHCMNOTIFICATION out){
    if(!notice||!out||directory.registered>=2||f->FilterType!=CM_NOTIFY_FILTER_TYPE_DEVICEINTERFACE)return CR_FAILURE;
    directory.callback=notice;
    directory.context=context;
    *out=reinterpret_cast<HCMNOTIFICATION>(&directory.opaque[directory.registered++]);
    return CR_SUCCESS;
}
CONFIGRET drop_watch(HCMNOTIFICATION watch){
    ++directory.removed;
    if(directory.interrupt&&directory.removed==2)
        directory.callback(watch,directory.context,CM_NOTIFY_ACTION_DEVICEINTERFACEREMOVAL,nullptr,0);
    return directory.fail_at==directory.removed?CR_FAILURE:CR_SUCCESS;
}
}
#define CM_Register_Notification add_watch
#define CM_Unregister_Notification drop_watch
#include "target.hpp"
namespace {
using namespace d01;
void retirement(int failure,bool interrupt){
    directory={};
    directory.fail_at=failure;
    directory.interrupt=interrupt;
    bool ok=false;
    {
        WatchInterfaces watch;
        watch.arm();
        watch.unchanged();
        check(!directory.context,"callback must not retain an owner address");
        try { watch.finish(); ok=true; }
        catch(const std::runtime_error&){}
    }
    check(ok==(!failure&&!interrupt)&&directory.registered==2&&directory.removed==2,
        "missing, duplicate or racing removal");
}
void test() {
    Handles h;
    h.guard.h=CreateEventW(nullptr,TRUE,FALSE,nullptr);
    Unique source,copy;
    source.h=CreateEventW(nullptr,TRUE,FALSE,nullptr);
    check(h.guard.valid()&&source.valid(),"event");
    check(h.distinct(source),"unusable object comparison");
    check(!h.distinct(h.guard),"same object misidentified");
    check(h.duplicate(source,copy).ok&&h.equal(source,copy),"duplicate identity");
    auto a=h.rights(source),b=h.rights(copy);
    check(a.known&&b.known&&a.granted==b.granted&&a.granted!=0,"no grant evidence");
    check(h.close(source).ok,"source close");
    check(SetEvent(copy.h)&&WaitForSingleObject(copy.h,0)==WAIT_OBJECT_0&&
        WaitForSingleObject(h.guard.h,0)==WAIT_TIMEOUT,"duplicate lifetime");
    check(h.close(copy).ok&&h.close(h.guard).ok,"release");
    retirement(0,false);
    retirement(1,false);
    retirement(2,false);
    retirement(0,true);
    check(directory.callback(nullptr,nullptr,CM_NOTIFY_ACTION_DEVICEINTERFACEREMOVAL,nullptr,0)==ERROR_SUCCESS,
          "late callback uses process state only");
    std::puts("D01_HANDLE_EVENT_ONLY distinct same grant lifetime and mock notification retirement");
}
}
int main(){
    try{test();return 0;}
    catch(const std::exception& e){
        std::fprintf(stderr,"%s detail=%lu\n",e.what(),GetLastError());return 1;
    }
}
