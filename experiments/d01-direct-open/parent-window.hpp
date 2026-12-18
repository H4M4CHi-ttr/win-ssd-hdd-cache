// ADR-023. Compile-time experiment only. No driver, debugger, command line or live gate.
#pragma once
#include "issue.hpp"
#include <bit>
#include <type_traits>

namespace d01 {
struct ParentScope {
    U session_lo,session_hi,boot,generation,target,pid,tid,operation;
    bool operator==(const ParentScope&) const=default;
};
struct ParentReceipt {
    U version;
    ParentScope scope;
    U desired,share,disposition,flags,begin,returned,handle,mask,observed,ack,closed;
};
static_assert(std::is_trivially_copyable_v<ParentReceipt> && sizeof(ParentReceipt)==20*sizeof(U));

// A single synchronous owner. External durable one-shot intent and an independent
// deadline are mandatory. The local latch alone does not survive a process exit.
class ParentWindow {
    bool used=false;
public:
    ParentWindow()=default;
    ParentWindow(const ParentWindow&)=delete;
    ParentWindow& operator=(const ParentWindow&)=delete;

    template<class Actor,class Gate>
    ParentReceipt once(Actor& actor,Binding target,ParentScope scope,Gate& gate){
        check(!used,"spent");used=true;
        check(target.disk==1 && target.os==0 && target.ordinal==1,"wrong fixture");
        check((scope.session_lo||scope.session_hi) && scope.boot && scope.generation &&
              scope.target && scope.pid && scope.pid<=MAXDWORD && scope.tid &&
              scope.tid<=MAXDWORD && scope.operation==1,"unbound operation");
        ParentReceipt r{1,scope,rw,3,3,0x20000000};
        typename Actor::Owned h;
        gate.confirm(scope); // verified target, stable names, supervisor and observable boundaries
        gate.commit(scope); // persist before acquire, ambiguous delivery stays spent
        r.begin=gate.tick();
        check(r.begin!=0,"clock");
        const auto opened=actor.acquire(Route::numbered,h);
        r.returned=gate.tick();
        check(opened.ok && !opened.error && r.returned>r.begin,"failed open or tied clock");
        auto rights=actor.rights(h);
        check(rights.known && (rights.granted&3)==3 && actor.distinct(h),"unconfirmed grant or old guard");
        r.mask=rights.granted;
        r.handle=gate.value(h); // private process-local handle only, never a kernel address
        r.observed=gate.tick();
        check(r.handle && r.handle!=~U{} && r.observed>=r.returned,"no handle");
        gate.held(r); // acknowledgement while h is owned, before release
        r.ack=gate.tick();
        check(r.ack>r.observed,"missing observation interval");
        auto released=actor.close(h);
        r.closed=gate.tick();
        check(released.ok && !released.error && r.closed>r.ack,"release");
        gate.recheck(scope);
        return r;
    }
};
}
