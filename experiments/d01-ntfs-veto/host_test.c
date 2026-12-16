/* Host-only harness. This translation unit never uses OS device or driver APIs. */
#ifdef NDEBUG
#error This host test requires assertions.
#endif
#include "host_ddi.h"
#include "D01Veto.c"

static const WCHAR volume[] = L"\\??\\Volume{dd776644-aaaa-bbbb-cccc-aaaabbbbcccc}";
static const WCHAR device[] = L"\\Device\\HarddiskVolume8";
static FLT_RELATED_OBJECTS objects = {.Volume = (PFLT_VOLUME)1};
static NTSTATUS attach(ULONG flags)
{
    return D01Setup(&objects, flags, FILE_DEVICE_DISK_FILE_SYSTEM, FLT_FSTYPE_NTFS);
}
static void dispatch(ULONG code, UCHAR minor, int deny)
{
    FLT_IO_PARAMETER_BLOCK params = {0};
    FLT_CALLBACK_DATA data = {.Iopb = &params};
    PVOID completion = (PVOID)1;
    params.MinorFunction = minor;
    params.MajorFunction = IRP_MJ_FILE_SYSTEM_CONTROL;
    params.Parameters.FileSystemControl.Common.FsControlCode = code;
    if (code == FSCTL_EXTEND_VOLUME)
        params.Parameters.FileSystemControl.Common.InputBufferLength = sizeof(LARGE_INTEGER);
    data.IoStatus.Status = STATUS_SUCCESS;
    data.IoStatus.Information = 53;
    FLT_CALLBACK_DATA saved = data;
    FLT_IO_PARAMETER_BLOCK original = params;
    assert(FakeRegistered && FakePre);
    FLT_PREOP_CALLBACK_STATUS out = FakePre(&data, &objects, &completion);
    assert(!completion && !memcmp(&original, &params, sizeof(params)));
    if (deny) {
        assert(out == FLT_PREOP_COMPLETE && data.IoStatus.Status == STATUS_ACCESS_DENIED);
        assert(data.IoStatus.Information == 0);
    } else {
        assert(out == FLT_PREOP_SUCCESS_NO_CALLBACK);
        assert(!memcmp(&data, &saved, sizeof(saved)));
    }
}

// Match the complete control sequence from trial 89F5CD2D. These are
// decisions on individual pre-operations, with no inferred parent request.
static int replay_observed_controls(void)
{
    static const struct { ULONG code, count; int deny; } runs[] = {
        {FSCTL_CORRUPTION_HANDLING, 2, 0},
        {FSCTL_GET_NTFS_VOLUME_DATA, 1, 0},
        {FSCTL_CORRUPTION_HANDLING, 6, 0},
        {FSCTL_ALLOW_EXTENDED_DASD_IO, 4, 0},
        {FSCTL_LOCK_VOLUME, 1, 1},
        {FSCTL_DISMOUNT_VOLUME, 1, 1},
        {FSCTL_ALLOW_EXTENDED_DASD_IO, 1, 0},
        {FSCTL_LOCK_VOLUME, 1, 1},
        {FSCTL_DISMOUNT_VOLUME, 1, 1},
        {FSCTL_CORRUPTION_HANDLING, 4, 0},
        {FSCTL_GET_NTFS_VOLUME_DATA, 1, 0},
    };
    _Static_assert(sizeof(FakeLast) == sizeof(D01Event), "host capture size");
    LONG64 seq = 2; // start and bind
    for (size_t i = 0; i < RTL_NUMBER_OF(runs); ++i) {
        for (ULONG j = 0; j < runs[i].count; ++j) {
            const D01Event expected = {
                ++seq, runs[i].deny ? Deny : Pass, IRP_MN_USER_FS_REQUEST, runs[i].code,
                runs[i].deny ? (ULONG)STATUS_ACCESS_DENIED : 0, 0, 0
            };
            dispatch(runs[i].code, IRP_MN_USER_FS_REQUEST, runs[i].deny);
            if (FakeEvents != seq || memcmp(FakeLast, &expected, sizeof(expected))) {
                fprintf(stderr, "unexpected control record at event %lld\n", seq);
                return 0;
            }
        }
    }
    return seq == 25 && FakeDenied == 4;
}

// FSCTL_EXTEND_VOLUME is a volume operation. A physical disk device control
// must not be injected into a filesystem callback to simulate coverage.
static void check_resize_scope(void)
{
    _Static_assert(FSCTL_EXTEND_VOLUME == 0x900f0, "volume extension FSCTL");
    assert(Registration.OperationRegistration == Operations);
    assert(Operations[0].MajorFunction == IRP_MJ_FILE_SYSTEM_CONTROL);
    assert(Operations[0].PreOperation == FakePre);
    assert(Operations[1].MajorFunction == IRP_MJ_OPERATION_END);
    assert(Operations[0].MajorFunction != IRP_MJ_DEVICE_CONTROL);
    const UCHAR minors[] = {IRP_MN_USER_FS_REQUEST, IRP_MN_KERNEL_CALL};
    for (size_t i = 0; i < RTL_NUMBER_OF(minors); ++i) {
        const D01Event expected = {
            3 + (LONG64)i, Pass, minors[i], FSCTL_EXTEND_VOLUME, 0, 0, 0
        };
        dispatch(FSCTL_EXTEND_VOLUME, minors[i], 0);
        assert(!memcmp(FakeLast, &expected, sizeof(expected)));
    }
    assert(FakeEvents == 4 && !FakeDenied);
}

// Teardown is a separate notification. Simulate a later volume offer with
// the same names, without inventing a LOCK or a DISMOUNT request.
static void check_dismount_gap(void)
{
    FLT_RELATED_OBJECTS next = {.Volume = (PFLT_VOLUME)2, .Instance = (PFLT_INSTANCE)3};
    const ULONG dismount = FLTFL_INSTANCE_TEARDOWN_VOLUME_DISMOUNT;
    const ULONG automatic = FLTFL_INSTANCE_SETUP_AUTOMATIC_ATTACHMENT |
                            FLTFL_INSTANCE_SETUP_NEWLY_MOUNTED_VOLUME;
    assert(FakeEvents == 2 && !FakeDenied);
    assert(Registration.InstanceQueryTeardownCallback == NULL);
    Registration.InstanceTeardownStartCallback(&objects, dismount);
    assert(FakeEvents == 3 && FakeLast[2] == TearDown && FakeLast[4] == dismount);
    int before = FakeLookups;
    assert(Registration.InstanceSetupCallback(&next, automatic,
        FILE_DEVICE_DISK_FILE_SYSTEM, FLT_FSTYPE_NTFS) == STATUS_FLT_DO_NOT_ATTACH);
    assert(Registration.InstanceSetupCallback(&next, FLTFL_INSTANCE_SETUP_MANUAL_ATTACHMENT,
        FILE_DEVICE_DISK_FILE_SYSTEM, FLT_FSTYPE_NTFS) == STATUS_FLT_DO_NOT_ATTACH);
    assert(FakeLookups == before && FakeEvents == 3 && !FakeDenied);
}

static void reset_image(void)
{
    assert(!FakeProvider && !FakeRegistered && !FakePre);
    Attached = Lost = FakeEvents = FakeEndLost = FakeEndCount = FakeDenied = 0;
    Next = 0;
}

int main(void)
{
    DRIVER_OBJECT driver = {0};
    UNICODE_STRING reg = {0};
    FakeVolume = volume;
    FakeDevice = device;
    FakeParametersOk = 0;
    assert(!NT_SUCCESS(DriverEntry(&driver, &reg)));
    assert(!FakeRegistered && !FakeProvider);
    FakeParametersOk = 1;
    FakeStartFails = 1;
    assert(!NT_SUCCESS(DriverEntry(&driver, &reg)));
    assert(!FakeRegistered && !FakeProvider);
    FakeStartFails = 0;
    FakeEvents = 0;
    assert(NT_SUCCESS(DriverEntry(&driver, &reg)));
    assert(FakeRegistered && FakeProvider);
    assert(attach(1) == STATUS_FLT_DO_NOT_ATTACH);
    assert(attach(3) == STATUS_FLT_DO_NOT_ATTACH);
    assert(!FakeLookups);
    assert(D01Setup(&objects,2,0,FLT_FSTYPE_NTFS)==STATUS_FLT_DO_NOT_ATTACH);
    assert(D01Setup(&objects,2,FILE_DEVICE_DISK_FILE_SYSTEM,0)==STATUS_FLT_DO_NOT_ATTACH);
    FakeBoot = 1;
    assert(attach(2) == STATUS_FLT_DO_NOT_ATTACH);
    FakeBoot = 0;
    FakeVolume = L"\\??\\Volume{dd776644-aaaa-bbbb-cccc-aaaabbbbcccd}";
    assert(attach(2) == STATUS_FLT_DO_NOT_ATTACH);
    FakeVolume = volume;
    FakeDevice = L"\\Device\\HarddiskVolume9";
    assert(attach(2) == STATUS_FLT_DO_NOT_ATTACH);
    FakeDevice = device;
    assert(attach(2) == STATUS_SUCCESS);
    assert(attach(2) == STATUS_FLT_DO_NOT_ATTACH);
    dispatch(FSCTL_LOCK_VOLUME, IRP_MN_USER_FS_REQUEST, 1);
    dispatch(FSCTL_DISMOUNT_VOLUME, IRP_MN_KERNEL_CALL, 1);
    dispatch(FSCTL_LOCK_VOLUME, IRP_MN_KERNEL_CALL, 1);
    dispatch(FSCTL_DISMOUNT_VOLUME, IRP_MN_USER_FS_REQUEST, 1);
    dispatch(FSCTL_LOCK_VOLUME, 2, 0);
    dispatch(FSCTL_GET_NTFS_VOLUME_DATA, 0, 0);
    dispatch(0x12345678, 0, 0);
    assert(FakeEvents == 9 && FakeDenied == 4);
    FakeLogFails = 1;
    dispatch(FSCTL_LOCK_VOLUME,0,1);
    FakeLogFails = 0;
    D01Teardown(&objects,2);
    assert(NT_SUCCESS(D01Unload(0)));
    assert(!FakeRegistered && !FakeProvider && FakeEndCount==1 && FakeEndLost);

    reset_image();
    assert(NT_SUCCESS(DriverEntry(&driver, &reg)));
    assert(attach(2) == STATUS_SUCCESS);
    if (!replay_observed_controls()) return 2;
    D01Teardown(&objects, 2);
    assert(NT_SUCCESS(D01Unload(0)));
    assert(FakeEvents == 27 && FakeEndCount == 1 && !FakeEndLost);
    puts("89F5CD2D: 23 registered pre-operations, 19 passes and 4 denials matched");

    reset_image();
    assert(NT_SUCCESS(DriverEntry(&driver, &reg)));
    assert(attach(2) == STATUS_SUCCESS);
    check_resize_scope();
    D01Teardown(&objects, 2);
    assert(NT_SUCCESS(D01Unload(0)));
    assert(FakeEvents == 6 && FakeEndCount == 1 && !FakeEndLost);
    puts("D01 resize: two volume extension passes, no device control registration");

    reset_image();
    assert(NT_SUCCESS(DriverEntry(&driver, &reg)));
    assert(attach(FLTFL_INSTANCE_SETUP_MANUAL_ATTACHMENT) == STATUS_SUCCESS);
    check_dismount_gap();
    assert(NT_SUCCESS(D01Unload(0)));
    assert(FakeEvents == 4 && FakeEndCount == 1 && !FakeEndLost);
    puts("D01 teardown: no prior control, neither new offer attached in this load");

    reset_image();
    assert(NT_SUCCESS(DriverEntry(&driver, &reg)));
    assert(attach(2) == STATUS_SUCCESS);
    for (int i=0; i<1040; ++i) dispatch(FSCTL_DISMOUNT_VOLUME,0,1);
    assert(FakeEvents == EVENT_CAP && FakeDenied == EVENT_CAP-2);
    D01Teardown(&objects,2);
    assert(NT_SUCCESS(D01Unload(0)));
    assert(!FakeRegistered && !FakeProvider && FakeEndCount==1 && FakeEndLost);
    assert(FakeEvents == EVENT_CAP+1);
    assert(Next == 1044);
    puts("D01 checks: startup/unwind, attach isolation, repeated veto, passthrough, loss and bounded teardown passed");
    return 0;
}
