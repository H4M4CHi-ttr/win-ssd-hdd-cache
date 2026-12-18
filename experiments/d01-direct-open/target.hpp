// Windows SDK boundary for the single synthetic Windows guest. There is
// deliberately no user-defined path, storage control, sector or write API.
#pragma once
#include "issue.hpp"
#include <cfgmgr32.h>
#include <setupapi.h>
#include <winioctl.h>
#include <winternl.h>
#include <bcrypt.h>
#include <algorithm>
#include <bit>
#include <cwctype>
#include <string_view>

namespace d01 {
constexpr GUID disks{0x53f56307,0xb6bf,0x11d0,{0x94,0xf2,0,0xa0,0xc9,0x1e,0xfb,0x8b}};
constexpr GUID children{0x53f5630a,0xb6bf,0x11d0,{0x94,0xf2,0,0xa0,0xc9,0x1e,0xfb,0x8b}};
static_assert(IOCTL_STORAGE_GET_DEVICE_NUMBER==number_code && sizeof(STORAGE_DEVICE_NUMBER)==12);
static_assert((GENERIC_READ|GENERIC_WRITE)==rw);
constexpr wchar_t root[]=LR"(C:\P04-Lab\one-io-run)";
constexpr wchar_t canonical[]=LR"(\\.\PhysicalDrive1)";

class Unique {
public:
    HANDLE h=INVALID_HANDLE_VALUE;
    bool valid() const {return h!=nullptr&&h!=INVALID_HANDLE_VALUE;}
    Unique()=default;
    Unique(const Unique&)=delete;
    Unique& operator=(const Unique&)=delete;
    ~Unique(){if(valid())CloseHandle(h);}
};
inline Result state(BOOL success){return {success!=FALSE,success?0u:GetLastError()};}

inline std::array<unsigned char,32> hash(const std::wstring& id) {
    std::array<unsigned char,32> digest{};
    check(!id.empty()&&id.size()<MAX_DEVICE_ID_LEN,"instance size");
    BCRYPT_ALG_HANDLE h{};
    check(BCryptOpenAlgorithmProvider(&h,BCRYPT_SHA256_ALGORITHM,nullptr,0)==0,"hash provider");
    const auto r=BCryptHash(h,nullptr,0,reinterpret_cast<PUCHAR>(const_cast<wchar_t*>(id.c_str())),
        static_cast<ULONG>((id.size()+1)*sizeof(wchar_t)),digest.data(),static_cast<ULONG>(digest.size()));
    BCryptCloseAlgorithmProvider(h,0);
    check(r==0,"hash input");
    return digest;
}
inline bool matches_instance(DEVINST dev,const std::array<unsigned char,32>& expected) {
    wchar_t id[MAX_DEVICE_ID_LEN]{};
    check(CM_Get_Device_IDW(dev,id,MAX_DEVICE_ID_LEN,0)==CR_SUCCESS,"instance unavailable");
    // The WMI pin is uppercase ASCII. Compare the whole opaque instance,
    // including the UTF-16 terminator. Do not fold other characters.
    const auto n=wcsnlen_s(id,MAX_DEVICE_ID_LEN);
    check(n&&n<MAX_DEVICE_ID_LEN,"instance length");
    for(size_t i=0;i<n;++i){
        if(id[i]<L'!'||id[i]>L'~')return false;
        if(id[i]>=L'a'&&id[i]<=L'z')id[i]-=L'a'-L'A';
    }
    if(hash(id)!=expected)return false;
    // A matching pin with a failed reverse lookup aborts the enumeration.
    // Never fall through to another interface on an identity conflict.
    DEVINST resolved{};
    check(dev!=0&&CM_Locate_DevNodeW(&resolved,id,CM_LOCATE_DEVNODE_NORMAL)==CR_SUCCESS&&
          resolved==dev,"unconfirmed instance binding");
    return true;
}
inline bool selected(DEVINST dev) {
    constexpr std::array<unsigned char,32> expected{
        0x94,0x7a,0x0d,0x1e,0x97,0x32,0x40,0xed,0xf1,0x5d,0x30,0xc2,0x16,0x05,0x10,0x4e,
        0x12,0x78,0xf3,0xf7,0x50,0xeb,0x98,0x4d,0x47,0x32,0x5c,0x35,0x06,0x96,0xc4,0xe1};
    return matches_instance(dev,expected);
}
struct Set {
    HDEVINFO info;
    explicit Set(const GUID& id):info(SetupDiGetClassDevsW(&id,nullptr,nullptr,DIGCF_PRESENT|DIGCF_DEVICEINTERFACE)){
        check(info!=INVALID_HANDLE_VALUE,"interface set");
    }
    ~Set(){SetupDiDestroyDeviceInfoList(info);}
    Set(const Set&)=delete;
    Set& operator=(const Set&)=delete;
};
struct Endpoint {
    DEVINST node{};
    std::wstring name;
    bool operator==(const Endpoint&)const=default;
};
// Optional counts for a separate metadata-only pass. Never use counts
// to select an endpoint or to infer the absence of an OS partition.
struct PartitionReport {
    unsigned returned{},removed{},inactive{},on_disk_node{},other_parent{},direct{};
    bool operator==(const PartitionReport&)const=default;
};
inline Endpoint select(const GUID& kind,DEVINST parent=0,PartitionReport* report=nullptr) {
    if(report){
        check(parent&&kind==children,"partition census scope");
        *report={};
    }
    Set set(kind);
    Endpoint matched;
    for(DWORD i=0;;++i){
        check(i<128,"interface count");
        SP_DEVICE_INTERFACE_DATA iface{};iface.cbSize=sizeof(iface);
        if(!SetupDiEnumDeviceInterfaces(set.info,nullptr,&kind,i,&iface)){
            check(GetLastError()==ERROR_NO_MORE_ITEMS,"interface enumeration");break;
        }
        if(report){
            ++report->returned;
            if(iface.Flags&SPINT_REMOVED)++report->removed;
            else if(!(iface.Flags&SPINT_ACTIVE))++report->inactive;
        }
        if(!(iface.Flags&SPINT_ACTIVE)||(iface.Flags&SPINT_REMOVED))continue;
        alignas(SP_DEVICE_INTERFACE_DETAIL_DATA_W) std::array<unsigned char,4096> storage{};
        auto* detail=reinterpret_cast<SP_DEVICE_INTERFACE_DETAIL_DATA_W*>(storage.data());
        detail->cbSize=sizeof(*detail);
        SP_DEVINFO_DATA dev{};dev.cbSize=sizeof(dev);
        DWORD n{};
        check(SetupDiGetDeviceInterfaceDetailW(set.info,&iface,detail,
            static_cast<DWORD>(storage.size()),&n,&dev)&&n>=sizeof(*detail)&&n<=storage.size(),"interface data");
        if(parent){
            DEVINST found{};
            check(CM_Get_Parent(&found,dev.DevInst,0)==CR_SUCCESS,"partition ancestry");
            if(report){
                check(dev.DevInst&&found&&found!=dev.DevInst,"invalid devnode relation");
                if(dev.DevInst==parent)++report->on_disk_node;
                else if(found!=parent)++report->other_parent;
                else ++report->direct;
            }
            if(found!=parent)continue;
        }else if(!selected(dev.DevInst))continue;
        check(!matched.node&&dev.DevInst!=0,"ambiguous interface");
        constexpr auto off=offsetof(SP_DEVICE_INTERFACE_DETAIL_DATA_W,DevicePath);
        const size_t span=(n-off)/sizeof(wchar_t);
        check((n-off)%sizeof(wchar_t)==0&&span>=6&&
              wcsnlen_s(detail->DevicePath,span)==span-1,"path size");
        matched={dev.DevInst,detail->DevicePath};
    }
    check(parent!=0||matched.node!=0,"selected disk interface absent");
    return matched;
}
struct Targets {
    Endpoint disk,child;
    static Targets resolve(PartitionReport* report=nullptr){
        auto d=select(disks);
        auto c=select(children,d.node,report);
        check(c.node!=d.node&&c.name!=d.name&&d.name!=canonical&&c.name!=canonical,"interface collision");
        return {d,c};
    }
    bool operator==(const Targets&)const=default;
    const wchar_t* path(Route route)const{
        switch(route){
            case Route::numbered:return canonical;
            case Route::disk_alias:return disk.name.c_str();
            case Route::child:return child.name.c_str();
            default:throw std::runtime_error("route");
        }
    }
};

// Notifications are only a stop trigger. They cannot prove the absence of
// earlier grants. Observe before enumeration and retain the guard until
// after the independent participant has stopped.
struct WatchInterfaces {
    HCMNOTIFICATION disk{},child{};
    // Exactly one observation per process. No callback borrows stack
    // storage, even on exceptional exit or a failed unregister.
    inline static volatile LONG changed=0;
    static DWORD WINAPI signal(HCMNOTIFICATION,PVOID,CM_NOTIFY_ACTION,
                               PCM_NOTIFY_EVENT_DATA,DWORD) noexcept {
        InterlockedExchange(&changed,1);
        return ERROR_SUCCESS;
    }
    void watch(HCMNOTIFICATION& slot,const GUID& kind){
        CM_NOTIFY_FILTER f{};
        f.cbSize=sizeof(f); f.FilterType=CM_NOTIFY_FILTER_TYPE_DEVICEINTERFACE;
        f.u.DeviceInterface.ClassGuid=kind;
        check(CM_Register_Notification(&f,nullptr,signal,&slot)==CR_SUCCESS,"PnP watch unavailable");
    }
    void arm(){watch(disk,disks);watch(child,children);}
    void unchanged(){
        check(disk&&child&&!InterlockedCompareExchange(&changed,0,0),"observed device change");
    }
    bool retire() noexcept {
        bool ok=true;
        for(auto* slot:{&child,&disk}){
            if(!*slot)continue;
            auto id=*slot;
            *slot=nullptr;
            if(CM_Unregister_Notification(id)!=CR_SUCCESS)ok=false;
        }
        return ok&&!InterlockedCompareExchange(&changed,0,0);
    }
    void finish(){
        check(disk&&child,"missing notice owner");
        check(retire(),"changed target or failed notification retirement");
    }
    ~WatchInterfaces(){(void)retire();}
};
inline std::wstring current_link(){
    wchar_t path[1024]{};
    const DWORD n=QueryDosDeviceW(L"PhysicalDrive1",path,1024);
    check(n>1&&n<=1024&&wcsnlen_s(path,n)<n,"ambiguous DOS binding");
    return path;
}

// The fixed LU's VPD page 80 right-aligns the unit serial in a 36-byte
// field. Do not trim arbitrary whitespace, suffixes or partial prefixes.
inline bool fixture_serial(std::string_view field) {
    constexpr std::string_view fixed="P04NTFS-LAB-01";
    static_assert(fixed.size()==14);
    return field==fixed||(field.size()==36&&field.substr(22)==fixed&&
           field.find_first_not_of(' ')==22);
}
struct SerialWidths { unsigned interface_bytes{},numbered_bytes{}; };

class Handles {
public:
    using Owned=Unique;
    Targets target;
    Owned guard;
    WatchInterfaces instance;
    std::wstring numbered;
    void stable(){
        instance.unchanged();
        check(!numbered.empty()&&current_link()==numbered,"changed DOS binding");
        instance.unchanged();
    }
    bool available(Route r)const{return r!=Route::child||target.child.node!=0;}
    Result acquire(Route route,Owned& h)const {
        check(available(route),"unbound route");
        h.h=CreateFileW(target.path(route),GENERIC_READ|GENERIC_WRITE,FILE_SHARE_READ|FILE_SHARE_WRITE,
            nullptr,OPEN_EXISTING,FILE_FLAG_NO_BUFFERING,nullptr);
        return state(h.valid());
    }
    Result duplicate(const Owned& from,Owned& to)const {
        return state(DuplicateHandle(GetCurrentProcess(),from.h,GetCurrentProcess(),&to.h,0,FALSE,DUPLICATE_SAME_ACCESS));
    }
    bool distinct(const Owned& fresh)const {
        SetLastError(ERROR_SUCCESS);
        return !CompareObjectHandles(guard.h,fresh.h)&&GetLastError()==ERROR_NOT_SAME_OBJECT;
    }
    bool equal(const Owned& a,const Owned& b)const {return CompareObjectHandles(a.h,b.h)!=FALSE;}
    Rights rights(const Owned& h)const {
        PUBLIC_OBJECT_BASIC_INFORMATION out{};ULONG length{};
        const auto ntdll=GetModuleHandleW(L"ntdll.dll");
        const auto api=ntdll?GetProcAddress(ntdll,"NtQueryObject"):nullptr;
        if(!api)return {false,0};
        const auto get=std::bit_cast<decltype(&NtQueryObject)>(api);
        const auto rc=get(h.h,ObjectBasicInformation,&out,sizeof(out),&length);
        if(rc!=0||length!=sizeof(out))return {false,0};
        return {true,out.GrantedAccess};
    }
    Number query(const Owned& h)const {
        STORAGE_DEVICE_NUMBER result{};DWORD length{};
        const auto call=state(DeviceIoControl(h.h,IOCTL_STORAGE_GET_DEVICE_NUMBER,nullptr,0,&result,
            sizeof(result),&length,nullptr));
        return {call,length,result.DeviceType,result.DeviceNumber,result.PartitionNumber};
    }
    Result close(Owned& h)const {
        const auto old=h.h;
        h.h=INVALID_HANDLE_VALUE;
        return state(CloseHandle(old));
    }
    // Pre/post checks are not measured opens. Use the pinned interface
    // before touching the separately verified numbered name.
    void check_number(Binding scope,Route role,const Owned& handle,bool after)const {
        const auto result=query(handle);
        if(const auto cause=number_issue(result,scope,role)){
            // Captured even on refusal before any ETW or collector start.
            // A short reply does not expose the unreturned fields.
            std::fprintf(stderr,"D01_NUMBER phase=%s role=%u reason=%s error=%u bytes=%u\n",
                after?"after":"before",static_cast<unsigned>(role),cause,result.call.error,result.size);
            throw std::runtime_error("scope number unconfirmed");
        }
    }
    unsigned verify_parent(Binding scope,Route role,const Owned& parent,bool after)const{
        check_number(scope,role,parent,after);
        GET_LENGTH_INFORMATION len{};DWORD n{};
        check(DeviceIoControl(parent.h,IOCTL_DISK_GET_LENGTH_INFO,nullptr,0,&len,sizeof(len),&n,nullptr)
          &&n==sizeof(len)&&len.Length.QuadPart==67108864,"guard capacity");
        STORAGE_PROPERTY_QUERY q{};
        q.PropertyId=StorageDeviceProperty;q.QueryType=PropertyStandardQuery;
        alignas(STORAGE_DEVICE_DESCRIPTOR) unsigned char buf[2048]{};
        check(DeviceIoControl(parent.h,IOCTL_STORAGE_QUERY_PROPERTY,&q,sizeof(q),buf,sizeof(buf),&n,nullptr)
          &&n>=sizeof(STORAGE_DEVICE_DESCRIPTOR)&&n<=sizeof(buf),"guard response");
        STORAGE_DEVICE_DESCRIPTOR desc{};std::memcpy(&desc,buf,sizeof(desc));
        check(desc.BusType==BusTypeiScsi&&desc.Size<=n&&desc.Size>=sizeof(desc),"guard bus");
        auto reject=[&](const char* field,const char* reason,std::string_view raw={}){
            size_t left=0,right=0;
            while(left<raw.size()&&raw[left]==' ')++left;
            while(right<raw.size()&&raw[raw.size()-1-right]==' ')++right;
            std::fprintf(stderr,"D01_DESCRIPTOR phase=%s role=%u field=%s reason=%s bytes=%zu left_spaces=%zu right_spaces=%zu\n",
                after?"after":"before",static_cast<unsigned>(role),field,reason,raw.size(),left,right);
            throw std::runtime_error("descriptor mismatch");
        };
        auto field=[&](DWORD offset,const char* label){
            if(offset<offsetof(STORAGE_DEVICE_DESCRIPTOR,RawDeviceProperties)||offset>=desc.Size)
                reject(label,"offset");
            const auto p=reinterpret_cast<const char*>(buf+offset);
            const size_t max=desc.Size-offset;
            const size_t length=strnlen_s(p,max);
            if(length==max)reject(label,"unterminated");
            return std::string_view(p,length);
        };
        auto check_text=[&](DWORD offset,const char* label,std::string_view expected){
            const auto raw=field(offset,label);
            auto v=raw;
            while(!v.empty()&&v.back()==' ')v.remove_suffix(1);
            if(v!=expected)reject(label,"value",raw);
        };
        check_text(desc.VendorIdOffset,"vendor","P04LAB");
        check_text(desc.ProductIdOffset,"product","WINCACHEPROBE");
        const auto serial=field(desc.SerialNumberOffset,"serial");
        if(!fixture_serial(serial))reject("serial","value",serial);
        return static_cast<unsigned>(serial.size());
    }
    SerialWidths recheck(Binding scope,bool after){
        stable();
        check(scope.disk==1&&scope.os==0&&scope.ordinal==1&&Targets::resolve()==target,"changed binding");
        SerialWidths widths;
        widths.interface_bytes=verify_parent(scope,Route::disk_alias,guard,after);
        // Bind the actual DOS name in this caller's namespace before RW.
        // Never assume number equality from a separate process is enough.
        for(auto route:{Route::numbered,Route::child}){
            if(!available(route))continue;
            stable();
            Owned h;
            h.h=CreateFileW(target.path(route),GENERIC_READ,FILE_SHARE_READ|FILE_SHARE_WRITE,
                nullptr,OPEN_EXISTING,FILE_FLAG_NO_BUFFERING,nullptr);
            check(h.valid(),"unavailable probe entrance");
            if(route==Route::numbered)widths.numbered_bytes=verify_parent(scope,route,h,after);
            else {
                check_number(scope,route,h,after);
                PARTITION_INFORMATION_EX info{};DWORD bytes{};
                check(DeviceIoControl(h.h,IOCTL_DISK_GET_PARTITION_INFO_EX,nullptr,0,&info,sizeof(info),&bytes,nullptr)
                    &&bytes==sizeof(info)&&info.PartitionStyle==PARTITION_STYLE_MBR&&info.Mbr.PartitionType==PARTITION_IFS
                    &&info.PartitionNumber==1&&info.StartingOffset.QuadPart==1048576
                    &&info.PartitionLength.QuadPart==65011712&&!info.Mbr.BootIndicator,"partition geometry");
            }
            check(close(h).ok,"check handle");
        }
        stable();
        return widths;
    }
    SerialWidths prepare(Binding scope){
        check(scope.disk==1&&scope.os==0&&scope.ordinal==1,"binding");
        instance.arm();
        target=Targets::resolve();
        numbered=current_link();
        stable();
        guard.h=CreateFileW(target.disk.name.c_str(),GENERIC_READ,FILE_SHARE_READ|FILE_SHARE_WRITE,
            nullptr,OPEN_EXISTING,FILE_FLAG_NO_BUFFERING,nullptr);
        check(guard.valid(),"preexisting guard");
        return recheck(scope,false);
    }
};
}
