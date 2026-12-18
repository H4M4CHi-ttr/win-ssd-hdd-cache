// No device, session, KD or Windows handle activity. Outputs one synthetic wire example.
#include "test-actor.hpp"
#include "parent-window.hpp"
#include <iostream>
using namespace d01;
static_assert((FILE_GENERIC_READ | FILE_GENERIC_WRITE)==0x0012019f);

namespace {
constexpr ParentScope scope{11,12,21,22,31,41,42,1};
struct Gate {
    Fake& stub;
    int fail;
    bool armed{},spent{},observed{};
    U clock=100;
    U tick(){return ++clock;}
    void confirm(const ParentScope& x){
        check(x==scope,"session");
        check(fail!=1,"stale symbols");
        armed=true;
    }
    void commit(const ParentScope& x) {
        check(armed && x==scope && !spent && !stub.opens,"dispatch intent");
        spent=true;
        check(fail!=2,"lost dispatch ack");
    }
    U value(const Fake::Owned& h) const {
        check(spent && stub.active==1 && h.active,"handle lifetime");
        return fail==3 ? 0u : 44u;
    }
    void held(const ParentReceipt& r) {
        check(stub.active==1 && spent && stub.opens==1 && !observed,"bad hold");
        check(r.handle==44 && r.mask==3 && !r.closed && r.scope==scope,"held receipt");
        observed=true;
        check(fail!=4,"no independent ack");
    }
    void recheck(const ParentScope& x) {
        check(observed && stub.active==0 && x==scope && fail!=5,"changed generation");
    }
};

ParentReceipt trial(int fault,int caller=0,Binding binding={1,0,1}) {
    Fake f;
    f.fail=caller;f.at=1;
    Gate ctrl{f,fault};
    ParentWindow window;
    ParentReceipt r{};
    bool ok=false;
    try{r=window.once(f,binding,scope,ctrl);ok=true;}catch(const std::exception&){}
    bool rejected=false;
    try{(void)window.once(f,binding,scope,ctrl);}catch(const std::exception&){rejected=true;}
    check(rejected && !f.queries && !f.dups && !f.writes && !f.active,"leak or extra operation");
    bool issued=!(fault==1 || fault==2 || binding.disk!=1);
    check(f.opens==int(issued) && (!issued||ctrl.spent),"issue count");
    check(ok==(!fault&&!caller&&issued),"status");
    return r;
}
}
int main(){
    try{
        for(int i=1;i<=5;i++)trial(i);
        for(int i:{1,2,9})trial(0,i);
        trial(0,0,{0,0,1});
        const ParentReceipt r=trial(0);
        check(r.closed>r.ack && r.ack>r.observed && r.observed>=r.returned &&
              r.returned>r.begin && r.mask==3 && r.handle==44,"window");
        const auto bytes=std::bit_cast<std::array<unsigned char,sizeof(r)>>(r);
        for(auto byte:bytes)printf("%02x",static_cast<unsigned>(byte));
        puts("");
        return 0;
    }catch(const std::exception& e){std::cerr<<e.what()<<'\n';return 1;}
}
