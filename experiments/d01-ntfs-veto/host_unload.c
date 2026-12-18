/* Exercise the real registered callbacks with only in-memory DDI substitutes. */
#if !defined(D01_LAB_LIFECYCLE) || defined(NDEBUG)
#error checked lifecycle test required
#endif
#include "host_ddi.h"
static FLT_RELATED_OBJECTS Target = {.Volume=(PFLT_VOLUME)1, .Instance=(PFLT_INSTANCE)2};
static void Unregister(PFLT_FILTER);
static unsigned Count, Kinds[7], FailAt;
static NTSTATUS Write(REGHANDLE h,PCEVENT_DESCRIPTOR d,const GUID *a,
                      ULONG count,PEVENT_DATA_DESCRIPTOR data) {
    ULONG v[8];
    assert(Count<7 && d->Version==2 && data->Size==sizeof(v));
    memcpy(v,(void *)(ULONG_PTR)data->Ptr,sizeof(v));
    assert(v[0]==Count+1 && !v[1] && !v[3] && !v[5] && !v[7]);
    assert(v[4]==(v[2]==5?2u:0u));
    Kinds[Count++]=v[2];
    FakeLogFails=(Count==FailAt);
    return Event(h,d,a,count,data);
}
#undef EtwWrite
#define EtwWrite Write
#undef FltUnregisterFilter
#define FltUnregisterFilter Unregister
#include "D01Veto.c"

static void Unregister(PFLT_FILTER f) {
    assert(f==Registered && FakeRegistered && Count==4 && Kinds[3]==8);
    Registration.InstanceTeardownStartCallback(&Target,FLTFL_INSTANCE_TEARDOWN_FILTER_UNLOAD);
    FakePre=NULL;FakeRegistered=0;
}

int main(void) {
    DRIVER_OBJECT driver={0};
    UNICODE_STRING key={0};
    const unsigned expected[]={1,2,7,8,5,9,6};
    FakeParametersOk=1;
    FakeVolume=L"\\??\\Volume{dd776644-aaaa-bbbb-cccc-aaaabbbbcccc}";
    FakeDevice=L"\\Device\\HarddiskVolume8";
    for(unsigned i=0;i<2;i++) {
        Count=0;FailAt=i?4:0;Next=0;Lost=0;Attached=0;
        assert(DriverEntry(&driver,&key)==STATUS_SUCCESS && FakePre);
        assert(Registration.InstanceSetupCallback(&Target,FLTFL_INSTANCE_SETUP_MANUAL_ATTACHMENT,
               FILE_DEVICE_DISK_FILE_SYSTEM,FLT_FSTYPE_NTFS)==STATUS_SUCCESS);
        assert(Registration.FilterUnloadCallback(0)==STATUS_SUCCESS);
        assert(Count==7 && !memcmp(Kinds,expected,sizeof(expected)));
        assert(!FakePre && !FakeRegistered && !FakeProvider && FakeEndCount==(int)i+1);
        assert(FakeEndLost==(int)i && Lost==(LONG)i && !FakeDenied);
    }
    printf("D01 unload %u: seven edges, failed write marked lost\n",(unsigned)Descriptor.Id);
    return 0;
}
