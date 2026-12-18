/* #114. Use the table delivered to the real registration stub, never a
 * locally replaced entry. No device access, filesystem call or real ETW. */
#ifdef NDEBUG
#error Assertions must be enabled
#endif
#ifndef D01_LAB_EXTEND
#error Only for the separate extension candidate
#endif
#include "host_ddi.h"
#include "D01Veto.c"
#include <ntdddisk.h>

#define CHECK(e) do { if (!(e)) { fprintf(stderr,"extension hold at %d\n",__LINE__);return 2; } } while(0)

int main(void)
{
    DRIVER_OBJECT driver = {0};
    UNICODE_STRING key = {0};
    FLT_RELATED_OBJECTS target = {.Volume = (PFLT_VOLUME)1, .Instance = (PFLT_INSTANCE)2};
    static const struct {
        UCHAR minor;
        ULONG code, declared, denied, observed;
    } checks[] = {
        {IRP_MN_USER_FS_REQUEST, FSCTL_EXTEND_VOLUME, 8, 1, 8},
        {IRP_MN_KERNEL_CALL, FSCTL_EXTEND_VOLUME, 8, 1, 8},
        {IRP_MN_USER_FS_REQUEST, FSCTL_EXTEND_VOLUME, 7, 1, 7},
        {IRP_MN_KERNEL_CALL, FSCTL_EXTEND_VOLUME, 7, 1, 7},
        {IRP_MN_USER_FS_REQUEST, FSCTL_EXTEND_VOLUME, 0, 1, 0},
        {IRP_MN_KERNEL_CALL, FSCTL_EXTEND_VOLUME, 0, 1, 0},
        {IRP_MN_MOUNT_VOLUME, FSCTL_EXTEND_VOLUME, 8, 0, 0},
        {IRP_MN_VERIFY_VOLUME, FSCTL_EXTEND_VOLUME, 8, 0, 0},
        {IRP_MN_USER_FS_REQUEST, FSCTL_GET_NTFS_VOLUME_DATA, 8, 0, 0},
        {IRP_MN_KERNEL_CALL, FSCTL_LOCK_VOLUME, 4, 1, 0},
        {IRP_MN_USER_FS_REQUEST, FSCTL_DISMOUNT_VOLUME, 4, 1, 0}
    };
    CHECK(Descriptor.Id==4 && Descriptor.Version==1);
    FakeParametersOk=1;
    FakeVolume=L"\\??\\Volume{dd776644-aaaa-bbbb-cccc-aaaabbbbcccc}";
    FakeDevice=L"\\Device\\HarddiskVolume8";
    CHECK(DriverEntry(&driver,&key)==STATUS_SUCCESS);
    CHECK(FakePre==Registration.OperationRegistration->PreOperation);
    CHECK(Registration.OperationRegistration->MajorFunction==IRP_MJ_FILE_SYSTEM_CONTROL &&
          Registration.OperationRegistration[1].MajorFunction==IRP_MJ_OPERATION_END);
    _Static_assert(IOCTL_DISK_GROW_PARTITION!=FSCTL_EXTEND_VOLUME, "distinct controls");
    FakeBoot=1;
    CHECK(Registration.InstanceSetupCallback(&target,FLTFL_INSTANCE_SETUP_MANUAL_ATTACHMENT,
        FILE_DEVICE_DISK_FILE_SYSTEM,FLT_FSTYPE_NTFS)==STATUS_FLT_DO_NOT_ATTACH);
    FakeBoot=0;
    CHECK(Registration.InstanceSetupCallback(&target,FLTFL_INSTANCE_SETUP_MANUAL_ATTACHMENT,
        FILE_DEVICE_DISK_FILE_SYSTEM,FLT_FSTYPE_NTFS)==STATUS_SUCCESS);
    ULONG forwards=0;
    for (size_t i=0;i<sizeof(checks)/sizeof(checks[0]);i++) {
        FLT_IO_PARAMETER_BLOCK p={0};
        FLT_CALLBACK_DATA data={.Iopb=&p};
        PVOID ctx=(PVOID)1;
        p.MajorFunction=IRP_MJ_FILE_SYSTEM_CONTROL;
        p.MinorFunction=checks[i].minor;
        p.Parameters.FileSystemControl.Common.FsControlCode=checks[i].code;
        p.Parameters.FileSystemControl.Common.InputBufferLength=checks[i].declared;
        LARGE_INTEGER input;
        input.QuadPart=67584;
        if (checks[i].declared) p.Parameters.FileSystemControl.Buffered.SystemBuffer=&input;
        data.IoStatus.Information=91;
        const FLT_IO_PARAMETER_BLOCK before=p;
        const FLT_CALLBACK_DATA old=data;
        const FLT_PREOP_CALLBACK_STATUS ret=FakePre(&data,&target,&ctx);
        CHECK(!ctx && !memcmp(&p,&before,sizeof(p)) && input.QuadPart==67584);
        CHECK(FakeEvents==(int)i+3 && FakeLast[0]==i+3 && !FakeLast[1] && FakeLast[3]==checks[i].minor);
        CHECK(FakeLast[4]==((i==6||i==7)?0:checks[i].code) && !FakeLast[6] && FakeLast[7]==checks[i].observed);
        if (ret!=FLT_PREOP_COMPLETE) ++forwards;
        if (checks[i].denied) {
            CHECK(ret==FLT_PREOP_COMPLETE && data.IoStatus.Status==STATUS_ACCESS_DENIED &&
                  !data.IoStatus.Information && FakeLast[2]==Deny && FakeLast[5]==(ULONG)STATUS_ACCESS_DENIED);
        } else {
            CHECK(ret==FLT_PREOP_SUCCESS_NO_CALLBACK && !memcmp(&data,&old,sizeof(data)) &&
                  FakeLast[2]==Pass && !FakeLast[5]);
        }
    }
    CHECK(forwards==3 && FakeDenied==8);
    for (int missing=0;missing<2;missing++) {
        FLT_IO_PARAMETER_BLOCK p={0};
        FLT_CALLBACK_DATA data={.Iopb=&p};
        PVOID ctx=(PVOID)1;
        p.MajorFunction=IRP_MJ_FILE_SYSTEM_CONTROL;
        p.MinorFunction=IRP_MN_USER_FS_REQUEST;
        p.Parameters.FileSystemControl.Common.FsControlCode=FSCTL_EXTEND_VOLUME;
        p.Parameters.FileSystemControl.Common.InputBufferLength=8;
        if (!missing) FakeLogFails=1;
        else { Next=EVENT_CAP; Lost=0; }
        CHECK(FakePre(&data,&target,&ctx)==FLT_PREOP_COMPLETE && !ctx && Lost &&
              data.IoStatus.Status==STATUS_ACCESS_DENIED && data.IoStatus.Information==0);
        FakeLogFails=0;
    }
    D01Teardown(&target,FLTFL_INSTANCE_TEARDOWN_MANUAL);
    CHECK(D01Unload(0)==STATUS_SUCCESS && FakeEndCount==1 && FakeEndLost);
    puts("D01 EXTEND: registered pre-op, six extension denials, mount/verify/query pass, both losses held");
    return 0;
}
