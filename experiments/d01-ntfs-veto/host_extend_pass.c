/* ADR-021. Exercise only the registered pre-operation, with no live I/O. */
#if defined(NDEBUG) || !defined(D01_LAB_EXTEND)
#error Requires checked extension control
#endif
#include "host_ddi.h"
#include "D01Veto.c"
#define CHECK(x) do { if (!(x)) {fprintf(stderr,"control held %d\n",__LINE__);return 2;} } while(0)

int main(void) {
    DRIVER_OBJECT driver = {0};
    UNICODE_STRING key = {0};
    FLT_RELATED_OBJECTS target = {.Volume=(PFLT_VOLUME)1, .Instance=(PFLT_INSTANCE)2};
    const ULONG controls[] = {FSCTL_GET_NTFS_VOLUME_DATA, FSCTL_EXTEND_VOLUME,
        FSCTL_GET_NTFS_VOLUME_DATA, FSCTL_LOCK_VOLUME, FSCTL_DISMOUNT_VOLUME};
    FakeParametersOk=1;
    FakeVolume=L"\\??\\Volume{dd776644-aaaa-bbbb-cccc-aaaabbbbcccc}";
    FakeDevice=L"\\Device\\HarddiskVolume8";
#ifdef D01_LAB_WITNESS
    CHECK(Descriptor.Id==5 && Provider.Data1==0x49c0b2d8);
#else
    CHECK(Descriptor.Id==6 && Provider.Data1==0x9c5fdaae);
#endif
    CHECK(DriverEntry(&driver,&key)==STATUS_SUCCESS && FakePre);
    CHECK(Registration.InstanceSetupCallback(&target,0,FILE_DEVICE_DISK_FILE_SYSTEM,
          FLT_FSTYPE_NTFS)==STATUS_FLT_DO_NOT_ATTACH);
    CHECK(Registration.InstanceSetupCallback(&target,FLTFL_INSTANCE_SETUP_MANUAL_ATTACHMENT,
          FILE_DEVICE_DISK_FILE_SYSTEM,FLT_FSTYPE_NTFS)==STATUS_SUCCESS);
    CHECK(Registration.InstanceSetupCallback(&target,FLTFL_INSTANCE_SETUP_MANUAL_ATTACHMENT,
          FILE_DEVICE_DISK_FILE_SYSTEM,FLT_FSTYPE_NTFS)==STATUS_FLT_DO_NOT_ATTACH);
    for (unsigned i=0;i<7;i++){
        FLT_IO_PARAMETER_BLOCK p={0};
        FLT_CALLBACK_DATA d={.Iopb=&p};
        PVOID context=(PVOID)1;
        ULONG code=controls[i<5?i:1];
        p.MajorFunction=IRP_MJ_FILE_SYSTEM_CONTROL;
        p.MinorFunction=i==5 ? IRP_MN_VERIFY_VOLUME : IRP_MN_USER_FS_REQUEST;
        p.Parameters.FileSystemControl.Common.FsControlCode=code;
        p.Parameters.FileSystemControl.Common.InputBufferLength=code==FSCTL_EXTEND_VOLUME?8:0;
        p.Parameters.FileSystemControl.Buffered.SystemBuffer=(PVOID)1; /* never inspect */
        d.IoStatus.Information=77;
        const FLT_CALLBACK_DATA old=d;
        const FLT_IO_PARAMETER_BLOCK before=p;
        if(i==6)FakeLogFails=1;
        FLT_PREOP_CALLBACK_STATUS reply=FakePre(&d,&target,&context);
        CHECK(!context && !memcmp(&p,&before,sizeof(p)));
        CHECK(reply==FLT_PREOP_SUCCESS_NO_CALLBACK && !memcmp(&d,&old,sizeof(d)));
        if(i==6){CHECK(Lost);break;}
        CHECK(FakeLast[0]==i+3 && FakeLast[2]==Pass && !FakeLast[5] && !FakeLast[6]);
        CHECK(FakeLast[4]==(i==5?0u:code) && FakeLast[7]==(i==1?8u:0u));
    }
    FakeLogFails=0;
    D01Teardown(&target,FLTFL_INSTANCE_TEARDOWN_FILTER_UNLOAD);
    CHECK(FakeLast[2]==TearDown && FakeLast[4]==2);
    CHECK(D01Unload(0)==STATUS_SUCCESS && FakeEndCount==1 && FakeEndLost && !FakeDenied);
#ifdef D01_LAB_WITNESS
    puts("D01 lower: independent passive receipt and loss held");
#else
    puts("D01 pass: unprotected extension and loss held");
#endif
    return 0;
}
