// The only resources in this test are two unnamed process-local events
// and one duplicate. Instance lookup and notifications are mocked.
// No SetupDi enumeration, tracing or device access.
#include "records.hpp"
#include <cfgmgr32.h>
#include <algorithm>

namespace {
constexpr wchar_t pinned[]=L"SYNTHETIC\\FIXED\\ONE";
struct FakeIdentity {
    std::wstring text;
    DEVINST reverse=13;
    CONFIGRET status=CR_SUCCESS;
    unsigned lookups=0;
} identity;
CONFIGRET read_id(DEVINST dev,PWSTR out,ULONG count,ULONG flags){
    if(dev!=13||!out||flags||identity.text.size()>=count)return CR_FAILURE;
    std::copy_n(identity.text.c_str(),identity.text.size()+1,out);
    return CR_SUCCESS;
}
CONFIGRET locate_id(PDEVINST result,DEVINSTID_W id,ULONG flags){
    ++identity.lookups;
    if(!result||!id||wcscmp(id,pinned)||flags!=CM_LOCATE_DEVNODE_NORMAL)return CR_FAILURE;
    *result=identity.reverse;
    return identity.status;
}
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
#define CM_Get_Device_IDW read_id
#define CM_Locate_DevNodeW locate_id
#include "target.hpp"
namespace {
using namespace d01;
void selector(){
    const auto digest=d01::hash(pinned);
    for(auto text:{pinned,L"Synthetic\\FiXed\\One"}){
        identity={text};
        check(matches_instance(13,digest)&&identity.lookups==1,"unresolved parent");
        for(auto node:{14u,0u,13u}){
            identity={text,node,static_cast<CONFIGRET>(node==13?CR_FAILURE:CR_SUCCESS)};
            bool stopped=false;
            try{(void)matches_instance(13,digest);}
            catch(const std::runtime_error&){stopped=true;}
            check(stopped&&identity.lookups==1,"matched digest without confirmed node");
        }
    }
    for(auto text:{L"SYNTHETIC\\FIXED\\TWO",L"SYNTHETIC\\FIXED\\ON",L"SYNTHETIC\\FIXED\\ONE ",L"SYNTHETIC\\F\u0131XED\\ONE"}){
        identity={text};
        check(!matches_instance(13,digest)&&!identity.lookups,"changed full instance");
    }
}
void serial_shape(){
    const std::string fixed="P04NTFS-LAB-01";
    const std::string padded=std::string(22,' ')+fixed;
    check(fixture_serial(fixed)&&fixture_serial(padded),"supported unit serial form");
    for(const auto& invalid:{padded.substr(1)," "+padded,padded+" ",fixed+" ",std::string("\t")+padded.substr(1),
                            fixed.substr(1),fixed+"X",fixed.substr(0,13)+"2",std::string(36,' ')}){
        check(!fixture_serial(invalid),"other unit serial accepted");
    }
}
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
    selector();
    serial_shape();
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
    std::puts("D01_HANDLE_EVENT_ONLY serial forms, fixed node, distinct same grant lifetime and mock notification retirement");
}
}
int main(){
    try{test();return 0;}
    catch(const std::exception& e){
        std::fprintf(stderr,"%s detail=%lu\n",e.what(),GetLastError());return 1;
    }
}
