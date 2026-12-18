// No trace session, kernel objects, storage handles or real addresses.
#include "view.hpp"
#include "test-actor.hpp"
#include <algorithm>
using namespace d01;

namespace {
template<class T>
void put(std::array<unsigned char,256>& v, size_t off,T value) {
    check(off+sizeof(value)<=v.size(),"fixture");
    std::memcpy(v.data()+off,&value,sizeof(value));
}
struct Fixture{
    View v;
    U when=200;
    std::array<unsigned char,256> b{};
    void add(GUID id,BYTE op,BYTE ver,USHORT size,USHORT layout=EVENT_HEADER_FLAG_64_BIT_HEADER|EVENT_HEADER_FLAG_CLASSIC_HEADER){
        EVENT_RECORD a{};
        a.EventHeader.ProviderId=id;
        a.EventHeader.EventDescriptor.Opcode=op;
        a.EventHeader.EventDescriptor.Version=ver;
        a.EventHeader.Flags=layout;
        if(id==provider)a.EventHeader.EventDescriptor.Id=1;
        a.EventHeader.ProcessId=17; a.EventHeader.ThreadId=19;
        a.EventHeader.TimeStamp.QuadPart=static_cast<LONGLONG>(when++);
        a.UserData=b.data();a.UserDataLength=size;
        v.accept(a);
    }
    void load(const wchar_t* name, U base, BYTE op=3) {
        b.fill(0);put(b,0,base);put(b,8,U{0xe000});put(b,20,0xe300u);put(b,24,0x6b222619u);
        auto n=(std::wcslen(name)+1)*2;
        check(n+56<b.size(),"fixture name");std::memcpy(b.data()+56,name,n);
        add(image,op,3,static_cast<USHORT>(56+n));
    }
};
void save(const char* name,const Row* data,size_t n=1){
    FILE* out{};
    check(!fopen_s(&out,name,"wbx")&&out,"fixture exists");
    bool written=std::fwrite(data,sizeof(Row),n,out)==n;
    check(std::fclose(out)==0&&written,"fixture save failed");
}
void synthetic() {
    // Exercise the real SDK layout, policy template and pointer labeler together.
    Fake actor;
    observe(actor,{1,0,1});
    constexpr U p04=0xffff9abc00000000ULL, pm=p04+0x10000, lib=pm+0x10000;
    Fixture f{};
    f.when=1;
    f.load(L"p04-iscsi-lab.sys",p04);
    f.load(L"partmgr.sys",pm);
    f.load(L"classpnp.sys",lib);
    std::vector<Row> issuer;
    auto& b=f.b;
    for(const auto& a:actor.events){
        const U i=issuer.size()+1,role=a[0],step=a[1],fo=100+role,irp=200+i;
        Row r{mark,i*100,17,19,612,613,7,i};
        std::copy(a.begin(),a.end(),r.begin()+8);
        issuer.push_back(r);
        f.when=r[1]+1;
        b.fill(0);put(b,0,r);
        f.add(provider,0,1,sizeof(Row),EVENT_HEADER_FLAG_64_BIT_HEADER);
        if(step==closing&&role==2)continue;
        if(step==closing||step==releasing){
            b.fill(0);put(b,0,irp);put(b,8,fo);put(b,24,19u);
            f.add(file,65,3,28);put(b,0,irp+100);f.add(file,66,3,28);
        }
        if(step!=opening&&step!=querying)continue;
        if(step==opening){
            b.fill(0);put(b,0,irp);put(b,8,fo);put(b,16,19u);put(b,20,0x01000020u);put(b,28,3u);
            f.add(file,64,3,34);
        }
        unsigned match=0;
        for(U target:{pm+8,p04+0x18d0,lib+8}){
            b.fill(0);put(b,0,step==opening?0u:14u);put(b,8,target);
            put(b,16,fo);put(b,24,irp);put(b,32,++match);
            f.add(disk,34,2,36);
        }
        b.fill(0);put(b,0,lib+24);put(b,8,irp);put(b,16,9u);
        f.add(disk,52,2,20);put(b,0,p04+0x23f0);f.add(disk,37,2,20);
        b.fill(0);put(b,0,irp);put(b,8,9u);f.add(disk,53,2,12);
        while(match){put(b,8,match--);f.add(disk,35,2,12);}
        b.fill(0);put(b,0,irp);f.add(file,76,3,20);
    }
    auto& v=f.v;
    check(!v.malformed&&v.marks==transcript_size&&v.p04_loads==1,"fixture schema");
    v.rows.push_back({trailer,1,actor.frequency(),sizeof(void*),1,0,0,24,24,v.rows.size(),
        v.malformed,v.marks,v.images,v.p04_loads,v.p04_unloads,1638400});
    Row stopped{0xd011,1,820,0,0,0,24,flags,48,
        EVENT_TRACE_SYSTEM_LOGGER_MODE|EVENT_TRACE_FILE_MODE_SEQUENTIAL,612,613};
    Row final{0xd012,1,7,issuer.size(),612,613};
    save("open.issuer",issuer.data(),issuer.size());
    save("open.events",v.rows.data(),v.rows.size());
    save("open.stopped",&stopped);
    save("open.final",&final);
}
void test() {
    constexpr U base=0xffffd01234000000ULL,fo=0x6858000052ULL,irp=0x7124000042ULL;
    Fixture f{};
    f.load(L"\\SystemRoot\\System32\\drivers\\p04-iscsi-lab.sys",base);
    f.b.fill(0);put(f.b,8,base+0x18d0);put(f.b,16,fo);put(f.b,24,irp);put(f.b,32,72u);
    f.add(disk,34,2,36);
    check(f.v.rows.size()==1,"dispatch not decoded");
    auto a=f.v.rows[0];
    check(a[0]==34&&a[4]&&a[5]&&a[6]==72&&a[7]==dispatch&&a[8]==0,"dispatch");
    f.b.fill(0);put(f.b,0,base+0x23f0);put(f.b,8,irp);put(f.b,16,81u);
    f.add(disk,37,2,20);
    check(f.v.rows.back()[7]==observed&&f.v.rows.back()[4]==a[4],"observed completion");
    put(f.b,0,base+0x2500);
    f.add(disk,37,2,20);
    check(f.v.rows.back()[7]==other_p04,"release is not observed completion");
    f.b.fill(0);put(f.b,0,irp);put(f.b,8,fo);put(f.b,16,19u);put(f.b,20,0x01000020u);put(f.b,28,3u);
    f.add(file,64,3,34);
    check(f.v.rows.back()[4]==a[4]&&f.v.rows.back()[5]==a[5]&&f.v.rows.back()[6]==19&&f.v.rows.back()[9]==3,"file-create v3");
    for(const auto& row:f.v.rows)
        for(U x:row)check(x!=fo&&x!=irp&&x!=base+0x18d0,"raw value in projection");
    f.add(disk,34,2,35);
    f.add(disk,34,255,36);
    f.add(disk,34,2,36,EVENT_HEADER_FLAG_CLASSIC_HEADER|EVENT_HEADER_FLAG_32_BIT_HEADER);
    check(f.v.malformed==3,"malformed or changed shape ignored");
    f.load(L"\\SystemRoot\\System32\\drivers\\p04-iscsi-lab.sys",base,2);
    f.b.fill(0);put(f.b,8,base+0x18d0);
    f.add(disk,34,2,36);
    check(!f.v.rows.back()[7],"stale image");
}
}
int main(int argc,char** argv) {
    try {
        if(argc==2 && !std::strcmp(argv[1],"--project-synthetic"))synthetic();
        else if(argc==1)test();
        else return 2;
        puts("D01_VIEW_VERIFIED");return 0;
    }
    catch(const std::exception& e){std::fprintf(stderr,"%s\n",e.what());return 1;}
}
