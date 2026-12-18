// Offline only. Decode the pinned x64 layouts documented in README.md.
// Event data are unaligned and untrusted. No pointer from a trace is used
// as an address, copied to the output or treated as an object lifetime.
#pragma once
#include "records.hpp"
#include <algorithm>
#include <map>
#include <string_view>
#include <unordered_map>

namespace d01 {
class Bytes {
    const unsigned char* p;
    const size_t n;
public:
    explicit Bytes(const EVENT_RECORD& e):
        p(static_cast<const unsigned char*>(e.UserData)),n(e.UserDataLength) {}
    template<typename T> T read(size_t i) const {
        check(p && i<=n && n-i>=sizeof(T),"truncated field");
        T x;std::memcpy(&x,p+i,sizeof(x));return x;
    }
    unsigned word(size_t i) const {return read<unsigned>(i);}
    U ptr(size_t i) const {return read<U>(i);}
    bool terminated(size_t i) const {
        return n>=i+2 && (n-i)%2==0 && read<wchar_t>(n-2)==0;
    }
    std::wstring image_name() const {
        check(terminated(56) && n<=8248,"invalid image name");
        std::wstring s;
        for(size_t i=56;i+2<n;i+=2) {
            wchar_t c=read<wchar_t>(i);
            check(c!=0,"embedded NUL");
            if(c==L'\\')s.clear();
            else s.push_back(c>=L'A'&&c<=L'Z'?static_cast<wchar_t>(c+32):c);
        }
        return s;
    }
};
class Labels {
    std::unordered_map<U,U> map;
public:
    U id(U x) {
        if(!x)return 0;
        return map.try_emplace(x,map.size()+1).first->second;
    }
};
struct View {
    std::vector<Row> rows;
    unsigned malformed{},marks{},p04_loads{},p04_unloads{},images{};
private:
    struct Image {U end,group;};
    std::map<U,Image> drivers;
    Labels requests,files;
    void add(Row r){
        check(rows.size()<max_rows,"event cap");
        rows.push_back(r);
    }
    void module(const Bytes& data,unsigned op){
        // The low half is user-mode on this x64 fixture. Never resolve
        // addresses against overlapping per-process DLL mappings.
        const U start=data.ptr(0), length=data.ptr(8);
        if(start<0xffff800000000000ULL)return;
        ++images;
        check(images<65536 && length!=0 && start<=UINT64_MAX-length,"invalid module");
        auto it=drivers.find(start);
        if(op==4)return; // final rundown is not a new load
        if(op==2){
            if(it!=drivers.end()){
                if(it->second.group==other_p04)++p04_unloads;
                drivers.erase(it);
            }
            return;
        }
        auto name=data.image_name();
        U role=0;
        if(name==L"p04-iscsi-lab.sys"){
            check(length==0xe000 && data.word(24)==0x6b222619 && data.word(20)==0xe300,"P04 image metadata");
            ++p04_loads;
            role=other_p04;
        } else if(name==L"partmgr.sys")role=partition;
        else if(name==L"disk.sys")role=disk_class;
        else if(name==L"classpnp.sys")role=class_lib;
        else if(name==L"msiscsi.sys"||name==L"iscsiprt.sys"||name==L"storport.sys")role=port;
        if(it!=drivers.end() && op==3 && it->second.end==start+length && it->second.group==role){
            if(role==other_p04)--p04_loads;
            return;
        }
        const auto next=drivers.lower_bound(start);
        check((next==drivers.end()||next->first>=start+length)
            && (next==drivers.begin()||std::prev(next)->second.end<=start),"overlapping module");
        drivers.emplace(start,Image{start+length,role});
    }
    U routine(U address)const {
        auto it=drivers.upper_bound(address);
        if(it==drivers.begin())return 0;
        --it;
        if(address>=it->second.end)return 0;
        if(it->second.group!=other_p04)return it->second.group;
        // Matched to the one retained lab build. A module hit alone is
        // not a receipt from a device, nor is the shared dispatch routine.
        switch(address-it->first){
            case 0x18d0:return dispatch;
            case 0x23f0:return observed;
            default:return other_p04;
        }
    }
    void decode(const EVENT_RECORD& e){
        const auto &h=e.EventHeader;
        const auto &d=h.EventDescriptor;
        const auto op=d.Opcode,v=d.Version;
        const Bytes b(e);
        const auto n=e.UserDataLength;
        if(h.ProviderId==provider){
            check(d.Id==1 && v==1 && op==0 && n==sizeof(Row),"marker schema");
            Row r=b.read<Row>(0);
            check(r[0]==mark&&r[2]==h.ProcessId&&r[3]==h.ThreadId&&r[15]==0,"marker owner");
            r[15]=static_cast<U>(h.TimeStamp.QuadPart);
            ++marks;
            add(r);
            return;
        }
        const bool mod=h.ProviderId==image&&(op==2||op==3||op==4||op==10);
        const bool drv=h.ProviderId==disk&&(op==34||op==35||op==37||op==52||op==53);
        const bool fs=h.ProviderId==file&&(op==64||op==65||op==66||op==76);
        if(!mod&&!drv&&!fs)return;
        check((h.Flags&(EVENT_HEADER_FLAG_CLASSIC_HEADER|EVENT_HEADER_FLAG_64_BIT_HEADER|
            EVENT_HEADER_FLAG_32_BIT_HEADER))==(EVENT_HEADER_FLAG_CLASSIC_HEADER|EVENT_HEADER_FLAG_64_BIT_HEADER),
            "not x64 classic");
        check(h.TimeStamp.QuadPart>0,"no clock");
        if(mod){
            check((v==2||v==3)&&n>=58,"image version");module(b,op);return;
        }
        Row r{op,static_cast<U>(h.TimeStamp.QuadPart),h.ProcessId,h.ThreadId};
        r[10]=v;
        if(drv){
            check(v<=2,"driver version");
            if(op==34){
                check(n==36,"major call");
                r[4]=requests.id(b.ptr(24));r[5]=files.id(b.ptr(16));r[6]=b.word(32);
                r[7]=routine(b.ptr(8));r[8]=b.word(0);r[9]=b.word(4);
            }else if(op==35||op==53){
                check(n==12,"driver return");r[4]=requests.id(b.ptr(0));r[6]=b.word(8);
            }else{
                check(n==20,"driver completion");r[4]=requests.id(b.ptr(8));r[6]=b.word(16);r[7]=routine(b.ptr(0));
            }
        }else{
            check(v==2||v==3,"file version");
            r[4]=requests.id(b.ptr(0));
            if(op==76){
                check(n==20,"operation end");r[8]=b.word(16);
            }else{
                r[5]=files.id(b.ptr(v==2?16:8));
                r[6]=b.word(v==2?8:(op==64?16:24));
                if(op==64){
                    check(b.terminated(v==2?36:32),"create length");
                    r[8]=b.word(v==2?24:20);r[9]=b.word(v==2?32:28);
                }else check(n==(v==2?32:28),"cleanup or close");
            }
        }
        add(r);
    }
public:
    void accept(const EVENT_RECORD& e){
        try { decode(e); }
        catch(const std::runtime_error&){++malformed;}
    }
};
}
