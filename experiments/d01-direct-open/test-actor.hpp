// Shared synthetic handle ledger. No Windows calls.
#pragma once
#include "issue.hpp"
namespace d01 {
struct Fake {
    struct Owned {
        int* active{};
        void clear(){if(active){--*active;active=nullptr;}}
        ~Owned(){clear();}
        Owned()=default;
        Owned(const Owned&)=delete;
        Owned& operator=(const Owned&)=delete;
    };
    bool child=true;
    bool available(Route r)const{return r!=Route::child||child;}
    int active{},opens{},queries{},dups{},checks{},deadline{},writes{};
    std::vector<std::array<U,7>> events;
    int fail{},at=2;
    void record(Route role,Step step,U a=0,U b=0,U c=0,U d=0,U e=0){
        if(fail==8 && step==queried)throw std::runtime_error("record lost");
        events.push_back({static_cast<U>(role),step,a,b,c,d,e});
    }
    U frequency()const{return 10'000'000;}
    void permit(){++checks;check(!deadline||checks!=deadline,"supervision");}
    void bind(Owned&h){check(!h.active,"replaced live handle");++active;h.active=&active;}
    Result acquire(Route r,Owned& h){
        ++opens;check(static_cast<int>(r)==opens&&active==0,"route order");
        if(fail==1&&opens==at)return {false,32};
        bind(h);return {true,0};
    }
    Rights rights(const Owned& h) const{
        check(h.active!=nullptr,"grant lifetime");
        return fail==9?Rights{false,0}:Rights{true,3};
    }
    bool distinct(const Owned&h)const{return h.active&&fail!=2;}
    Number query(const Owned& h) {
        check(h.active&&active==1,"wrong live handle");
        ++queries;
        return {{fail!=3,fail==3?5u:0u},fail==4?8u:12u,7u,fail==5?0u:1u,
                 opens==3&&fail!=6?1u:0u};
    }
    Result duplicate(const Owned& source,Owned& other){
        check(source.active&&opens==2&&queries==2,"duplicate phase");
        bind(other);++dups;return {true,0};
    }
    bool equal(const Owned&a,const Owned&b)const{return a.active&&b.active&&fail!=7;}
    Result close(Owned&h){check(h.active!=nullptr,"double close");h.clear();return {true,0};}
};
}
