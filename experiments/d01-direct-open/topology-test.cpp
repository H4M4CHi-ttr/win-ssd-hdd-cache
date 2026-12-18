// Compile separately. All PnP, name and filter queries below are fakes.
// No disk, trace session, filter-manager connection or VM is used.
#include "records.hpp"
#include <cfgmgr32.h>
#include <setupapi.h>
#include <fltUser.h>
#include <algorithm>

namespace {
struct Port { DEVINST device,parent; DWORD flags=SPINT_ACTIVE; };
// Only the partition branch receives a synthetic parent. A call to the
// disk identity branch here is a test failure, never a live lookup.
[[noreturn]] CONFIGRET unexpected_get(DEVINST,PWSTR,ULONG,ULONG){
    throw std::logic_error("disk enumeration in synthetic partition test");
}
[[noreturn]] CONFIGRET unexpected_lookup(PDEVINST,DEVINSTID_W,ULONG){
    throw std::logic_error("disk lookup in synthetic partition test");
}
std::vector<Port> ports;
unsigned detailed{},parent_reads{},destroyed{},sets{};
HDEVINFO devs(const GUID*,PCWSTR text,HWND owner,DWORD flags){
    if(text||owner||flags!=(DIGCF_PRESENT|DIGCF_DEVICEINTERFACE))return INVALID_HANDLE_VALUE;
    ++sets;
    return static_cast<HDEVINFO>(&ports);
}
BOOL destroy(HDEVINFO value){++destroyed;return value==&ports;}
BOOL entry(HDEVINFO value,PSP_DEVINFO_DATA sub,const GUID*,DWORD pos,PSP_DEVICE_INTERFACE_DATA item){
    if(value!=&ports||sub||item->cbSize!=sizeof(*item)){SetLastError(ERROR_INVALID_PARAMETER);return FALSE;}
    if(pos>=ports.size()){SetLastError(ERROR_NO_MORE_ITEMS);return FALSE;}
    item->Flags=ports[pos].flags;item->Reserved=pos;
    return TRUE;
}
BOOL fake_detail(HDEVINFO,PSP_DEVICE_INTERFACE_DATA item,PSP_DEVICE_INTERFACE_DETAIL_DATA_W out,
            DWORD cap,PDWORD n,PSP_DEVINFO_DATA dev){
    ++detailed;
    constexpr wchar_t opaque[]=L"opaque-interface";
    *n=static_cast<DWORD>(offsetof(SP_DEVICE_INTERFACE_DETAIL_DATA_W,DevicePath)+sizeof(opaque));
    if(*n>cap||out->cbSize!=sizeof(*out)||dev->cbSize!=sizeof(*dev))return FALSE;
    std::memcpy(out->DevicePath,opaque,sizeof(opaque));
    dev->DevInst=ports.at(item->Reserved).device;
    return TRUE;
}
CONFIGRET parent_of(PDEVINST parent,DEVINST device,ULONG flags){
    ++parent_reads;
    for(auto p:ports)if(device==p.device&&p.parent&&!flags){*parent=p.parent;return CR_SUCCESS;}
    return CR_FAILURE;
}

struct Vol {std::wstring name;FLT_FILESYSTEM_TYPE type=FLT_FSTYPE_RAW;ULONG flags=0;};
std::vector<Vol> list;
size_t next_index{};
bool malformed{},fail_close{},fail_first{},fail_later{};
unsigned closed{};
HRESULT next_volume(HANDLE h,FILTER_VOLUME_INFORMATION_CLASS kind,LPVOID p,DWORD cap,LPDWORD n){
    if(h!=&list||kind!=FilterVolumeStandardInformation||fail_first||(fail_later&&next_index))return E_FAIL;
    if(next_index==list.size())return HRESULT_FROM_WIN32(ERROR_NO_MORE_ITEMS);
    using Info=FILTER_VOLUME_STANDARD_INFORMATION;
    const auto &v=list.at(next_index++);
    Info row{};row.FileSystemType=v.type;row.Flags=v.flags;row.FrameID=4;
    row.FilterVolumeNameLength=static_cast<USHORT>(v.name.size()*sizeof(wchar_t));
    constexpr auto off=offsetof(Info,FilterVolumeName);
    *n=static_cast<DWORD>(off+row.FilterVolumeNameLength);
    if(*n>cap)return HRESULT_FROM_WIN32(ERROR_INSUFFICIENT_BUFFER);
    auto* data=static_cast<unsigned char*>(p);
    std::memcpy(data,&row,off);
    std::memcpy(data+off,v.name.data(),row.FilterVolumeNameLength);
    if(malformed)--*n;
    return S_OK;
}
HRESULT first_volume(FILTER_VOLUME_INFORMATION_CLASS kind,LPVOID p,DWORD cap,LPDWORD n,PHANDLE handle){
    next_index=0;
    const auto result=next_volume(&list,kind,p,cap,n);
    *handle=result==S_OK?static_cast<HANDLE>(&list):INVALID_HANDLE_VALUE;
    return result;
}
HRESULT close_volume(HANDLE h){++closed;return h==&list&&!fail_close?S_OK:E_FAIL;}
}
#define SetupDiGetClassDevsW devs
#define SetupDiEnumDeviceInterfaces entry
#define SetupDiGetDeviceInterfaceDetailW fake_detail
#define SetupDiDestroyDeviceInfoList destroy
#define CM_Get_Parent parent_of
#define CM_Get_Device_IDW unexpected_get
#define CM_Locate_DevNodeW unexpected_lookup
#define FilterVolumeFindFirst first_volume
#define FilterVolumeFindNext next_volume
#define FilterVolumeFindClose close_volume
#define D01_SYNTHETIC_TOPOLOGY
#include "topology.cpp"

namespace {
using namespace d01;
template<typename F> void rejects(F f){
    try{f();}catch(const std::runtime_error&){return;}
    throw std::runtime_error("unexpected positive diagnosis");
}
void selector_test(){
    PartitionReport report{};
    auto pick=[&]{return d01::select(children,13,&report);};
    check(!pick().node&&report==PartitionReport{},"empty set");
    ports={{32,13,0},{33,13,SPINT_ACTIVE|SPINT_REMOVED},{13,3},{34,32}};
    check(!pick().node&&report==PartitionReport{4,1,1,1,1,0},"no direct child");
    check(detailed==2&&parent_reads==2,"inactive or removed queried");
    ports.push_back({35,13});
    auto found=pick();
    check(found.node==35&&report==PartitionReport{5,1,1,1,1,1},"direct child");
    check(d01::select(children,13)==found,"original and diagnostic selection differ");
    ports.push_back({36,13});
    rejects(pick);
    ports={{34,0}};rejects(pick);
    ports={{13,13}};rejects(pick);
    ports.assign(128,Port{41,42});rejects(pick);
    check(sets==destroyed&&sets==8,"device set lifetime");
}
void volume_test(){
    const std::wstring name=L"exact-target";
    auto get=[&](){return volume_sample(name);};
    check(get().matches==0&&closed==0,"empty list");
    list={{L"other"},{L"exact-target-longer"},{L"EXACT-TARGET"}};
    check(get().matches==0,"prefix or case match");
    list.push_back({name});auto raw=get();
    check(raw.matches==1&&raw.classification()==VolumeClass::raw,"raw name");
    list.back().type=FLT_FSTYPE_NTFS;
    check(get().classification()==VolumeClass::ntfs,"ntfs name");
    list.back().flags=FLTFL_VSI_DETACHED_VOLUME;
    check(get().classification()==VolumeClass::detached,"detached");
    list.push_back({name});
    check(get().classification()==VolumeClass::duplicate,"reused name");
    malformed=true;rejects(get);malformed=false;
    fail_close=true;rejects(get);fail_close=false;
    list={{std::wstring(L"exact-target\0other",18)}};rejects(get);
    list.assign(128,Vol{name});rejects(get);
    check(closed==9,"find handle leak or double close");
    list={{name}};fail_later=true;rejects(get);fail_later=false;
    check(closed==10,"accepted a partial search");
    fail_first=true;rejects(get);
    check(closed==10,"closed failed search");
}
}
int main(){
    try{selector_test();volume_test();}
    catch(const std::exception& e){std::fprintf(stderr,"failed: %s\n",e.what());return 1;}
    std::puts("PASS: synthetic partition relations and filter-name visibility");
}
