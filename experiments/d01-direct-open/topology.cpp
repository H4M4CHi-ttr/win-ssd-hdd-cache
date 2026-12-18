// L2-only metadata experiment. No device opens or storage I/O.
// A name in FltMgr is a hint. It never authorizes an attachment.
#include "target.hpp"
#include <fltUser.h>

namespace {
using namespace d01;
enum class VolumeClass { absent, duplicate, detached, raw, ntfs, other };
struct VolumeSample {
    unsigned matches{};
    ULONG flags{},frame{};
    FLT_FILESYSTEM_TYPE type{};
    bool operator==(const VolumeSample&)const=default;
    VolumeClass classification()const{
        if(!matches)return VolumeClass::absent;
        if(matches!=1)return VolumeClass::duplicate;
        if(flags&FLTFL_VSI_DETACHED_VOLUME)return VolumeClass::detached;
        if(type==FLT_FSTYPE_RAW)return VolumeClass::raw;
        if(type==FLT_FSTYPE_NTFS)return VolumeClass::ntfs;
        return VolumeClass::other;
    }
};

VolumeSample volume_sample(std::wstring_view current){
    check(!current.empty(),"empty DOS link");
    alignas(FILTER_VOLUME_STANDARD_INFORMATION) unsigned char buf[4096]{};
    DWORD bytes{};
    HANDLE search=INVALID_HANDLE_VALUE;
    constexpr auto kind=FilterVolumeStandardInformation;
    auto rc=FilterVolumeFindFirst(kind,buf,sizeof(buf),&bytes,&search);
    constexpr auto done=HRESULT_FROM_WIN32(ERROR_NO_MORE_ITEMS);
    if(rc==done)return {};
    check(rc==S_OK&&search&&search!=INVALID_HANDLE_VALUE,"volume list unavailable");
    VolumeSample sample{};
    try {
        for(unsigned i=0;;++i){
            check(i<128,"volume count");
            if(rc==done)break;
            using Info=FILTER_VOLUME_STANDARD_INFORMATION;
            constexpr auto start=offsetof(Info,FilterVolumeName);
            check(rc==S_OK&&bytes>=start&&bytes<=sizeof(buf),"volume reply");
            Info row{};
            std::memcpy(&row,buf,start);
            const auto n=row.FilterVolumeNameLength;
            check(!row.NextEntryOffset&&!(row.Flags&~static_cast<ULONG>(FLTFL_VSI_DETACHED_VOLUME))
                 &&n&&n%sizeof(wchar_t)==0&&n<=bytes-start,"volume layout");
            std::wstring label(n/sizeof(wchar_t),L'\0');
            std::memcpy(label.data(),buf+start,n);
            check(label.find(L'\0')==std::wstring::npos,"volume string");
            if(label==current){
                ++sample.matches;
                sample.flags=row.Flags;
                sample.type=row.FileSystemType;
                sample.frame=row.FrameID;
            }
            std::memset(buf,0,sizeof(buf));bytes=0;
            rc=FilterVolumeFindNext(search,kind,buf,sizeof(buf),&bytes);
        }
    }catch(...){
        (void)FilterVolumeFindClose(search);throw;
    }
    check(FilterVolumeFindClose(search)==S_OK,"volume search close");
    return sample;
}
#ifndef D01_SYNTHETIC_TOPOLOGY
const char* visibility(VolumeClass v){
    switch(v){
        case VolumeClass::absent:return "no_exact_name";
        case VolumeClass::duplicate:return "ambiguous";
        case VolumeClass::detached:return "detached";
        case VolumeClass::raw:return "raw";
        case VolumeClass::ntfs:return "ntfs";
        default:return "other";
    }
}
void guest_only(){
    constexpr wchar_t program[]=LR"(C:\P04-Lab\one-io-run\topology.exe)";
    wchar_t name[512]{};DWORD capacity=512;
    check(GetComputerNameW(name,&capacity)&&!_wcsicmp(name,L"P04-L2-TEST"),"guest");
    check(GetModuleFileNameW(nullptr,name,512)==wcslen(program)&&!_wcsicmp(name,program),"program");
    check(GetCurrentDirectoryW(512,name)==wcslen(root)&&!_wcsicmp(name,root),"directory");
    for(const auto p:{LR"(C:\P04-Lab)",root,program}){
        DWORD a=GetFileAttributesW(p);
        check(a!=INVALID_FILE_ATTRIBUTES&&!(a&FILE_ATTRIBUTE_REPARSE_POINT),"local paths");
    }
}
#endif
}
#ifndef D01_SYNTHETIC_TOPOLOGY
int wmain(int argc,wchar_t** argv){
    if(argc!=2||std::wcscmp(argv[1],L"--lab-topology"))return 2;
    try{
        guest_only();
        WatchInterfaces watch;
        watch.arm();
        PartitionReport first{},second{};
        const auto target=Targets::resolve(&first);
        const auto link=current_link();
        watch.unchanged();
        // FltMgr failure must not hide a separately stable PnP result.
        VolumeSample hint{};
        bool consistent=false;
        try{
            hint=volume_sample(link);
            consistent=volume_sample(link)==hint;
        }catch(const std::runtime_error&){}
        check(Targets::resolve(&second)==target&&first==second&&current_link()==link,
              "changing topology");
        watch.finish();
        const auto type=consistent?visibility(hint.classification()):"unknown";
        check(std::printf("D01_TOPOLOGY_V1 returned=%u removed=%u inactive=%u disk_node=%u "
            "other_parent=%u direct=%u flt_name_only=%s\n",first.returned,first.removed,
            first.inactive,first.on_disk_node,first.other_parent,first.direct,type)>0&&
            !std::fflush(stdout),"summary");
        return 4; // diagnostics only, irrespective of the number of matches
    }catch(const std::runtime_error& e){
        std::fprintf(stderr,"D01_TOPOLOGY_HELD %s\n",e.what());return 2;
    }catch(...){return 2;}
}
#endif
