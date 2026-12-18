// The only measured operation after the open is a 12-byte number query.
// Interface identities and the one pre-existing guard come from prepare().
#pragma once
#include "records.hpp"
namespace d01 {
enum class Route: U { session=0, numbered=1, disk_alias=2, child=3 };
enum Step: U { begin=1, opening=2, opened=3, grant=4, other_object=5,
    querying=6, queried=7, copying=8, copied=9, copy_grant=10, closing=11,
    closed=12, releasing=13, released=14, end=15, sealed=16, no_interface=17 };
constexpr U number_code=0x002d1080;
constexpr size_t transcript_size=2+3*9+5; // session, three routes, one duplicate
constexpr U rw=0xc0000000;
struct Result {bool ok; unsigned error;};
struct Rights {bool known;unsigned granted;};
struct Number {Result call;unsigned size,type,disk,ordinal;};
struct Binding {unsigned disk,os,ordinal;};
inline const char* number_issue(const Number& n,const Binding& binding,Route route){
    if(!n.call.ok||n.call.error)return "request_failed";
    if(n.size!=12)return "reply_length";
    if(n.type!=7)return "device_type";
    if(n.disk!=binding.disk)return "disk_mismatch";
    if(n.ordinal==MAXDWORD)return "no_partition_number";
    if(n.ordinal!=(route==Route::child?binding.ordinal:0))return "ordinal_mismatch";
    return nullptr;
}
inline bool matches(const Number& n,const Binding& binding,Route route){
    return !number_issue(n,binding,route);
}
template<class Adapter> void observe(Adapter& a,Binding target) {
    using Handle=typename Adapter::Owned;
    // Only the dedicated two-disk, one-primary-partition lab.
    check(target.disk==1&&target.os==0&&target.ordinal==1,"fixture scope");
    a.permit();
    a.record(Route::session,begin,target.disk,target.os,target.ordinal,a.frequency(),1);
    for(const auto route:{Route::numbered,Route::disk_alias,Route::child}){
        Handle source,copy;
        a.permit();
        if(!a.available(route)){
            a.record(route,no_interface);
            throw std::runtime_error("no bound child");
        }
        a.record(route,opening,rw,3,3,0x20000000);
        auto created=a.acquire(route,source);
        a.record(route,opened,created.ok,created.error);
        check(created.ok,"open refused");
        auto rights=a.rights(source);
        a.record(route,grant,rights.known,rights.granted);
        check(!rights.known||(rights.granted&3)==3,"unexpected grant");
        bool distinct=a.distinct(source);
        a.record(route,other_object,distinct);
        check(distinct,"prior object");
        a.permit();
        a.record(route,querying,number_code,12);
        const Number n=a.query(source);
        a.record(route,queried,n.call.ok,n.call.error,n.size,n.type,
            (static_cast<U>(n.ordinal)<<32)|n.disk);
        check(matches(n,target,route),"number not confirmed");
        if(route==Route::disk_alias){
            // Independent handle grant. No second direct open or second
            // IOCTL. Close the source while the duplicate still exists.
            a.permit();
            a.record(route,copying,2); // DUPLICATE_SAME_ACCESS
            const auto d=a.duplicate(source,copy);
            const bool same=d.ok&&a.equal(source,copy);
            a.record(route,copied,d.ok,d.error,same);
            check(same,"copy not the same object");
            const auto second=a.rights(copy);
            a.record(route,copy_grant,second.known,second.granted);
            check(!second.known||((second.granted&3)==3&&
                (!rights.known||second.granted==rights.granted)),"copy grant");
        }
        a.record(route,closing);
        auto c=a.close(source);
        a.record(route,closed,c.ok,c.error);
        check(c.ok,"close");
        if(route==Route::disk_alias){
            a.record(route,releasing);
            c=a.close(copy);
            a.record(route,released,c.ok,c.error);
            check(c.ok,"close copy");
        }
        a.permit();
        a.record(route,sealed);
    }
    a.record(Route::session,end);
}
}
