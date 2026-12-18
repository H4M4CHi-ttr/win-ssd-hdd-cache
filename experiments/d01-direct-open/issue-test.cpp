// This binary contains no live adapter or Windows storage calls.
#include "test-actor.hpp"
#include <algorithm>
using namespace d01;
namespace {
bool trial(Fake& f,Binding b={1,0,1}){
    bool ok=true;
    try{observe(f,b);}catch(const std::exception&){ok=false;}
    check(!f.active&&!f.writes,"handle leak");
    return ok;
}
void run(){
    Number value{{true,0},12,7,1,0};
    const Binding target{1,0,1};
    auto problem=[&](Route r) {
        const auto name=number_issue(value,target,r);
        return std::string(name?name:"");
    };
    check(problem(Route::numbered).empty()&&problem(Route::disk_alias).empty(),"whole");
    check(problem(Route::child)=="ordinal_mismatch","child is not a parent");
    value.ordinal=1;
    check(problem(Route::child).empty()&&problem(Route::disk_alias)=="ordinal_mismatch","partition");
    value.ordinal=MAXDWORD;
    for(auto r:{Route::numbered,Route::disk_alias,Route::child})
        check(!matches(value,target,r)&&problem(r)=="no_partition_number","sentinel");
    value.size=8;
    check(problem(Route::child)=="reply_length","do not decode a missing field");
    value.call={false,5};
    check(problem(Route::child)=="request_failed","Win32 failure");
    value={{true,0},12,7,0,0};
    check(problem(Route::numbered)=="disk_mismatch","OS number");
    value={{true,0},12,4,1,0};
    check(problem(Route::numbered)=="device_type","device type");
    Fake f;
    check(trial(f)&&f.opens==3&&f.queries==3&&f.dups==1,"no bounded observation");
    check(transcript_size==34&&f.events.size()==transcript_size&&f.events.back()[1]==end,"complete transcript");
    Fake no_child;no_child.child=false;
    check(!trial(no_child)&&no_child.opens==2&&no_child.queries==2&&no_child.events.back()[1]==17,
        "unavailable child must not block or replace the two parents");
    Fake bad;
    check(!trial(bad,{0,0,1})&&bad.opens==0,"OS not excluded");
    for(int fail=1;fail<=8;++fail){
        Fake x;x.fail=fail;check(!trial(x),"failure accepted");
        check(x.opens==(fail==1?2:fail==6?3:fail==7?2:1),"continued after failure");
        check(x.queries<=x.opens&&x.events.back()[1]!=end,"failure used as evidence");
    }
    Fake u;u.fail=9;check(trial(u)&&u.events.at(3)[2]==0,"unknown grant invented");
    for(int i=1;i<=f.checks;++i){
        Fake y;y.deadline=i;check(!trial(y)&&y.checks==i,"permit ignored");
    }
}
}
int main(){
    try{run();puts("D01_ISSUER_PASS");return 0;}
    catch(const std::exception& e){std::fprintf(stderr,"%s\n",e.what());return 1;}
}
