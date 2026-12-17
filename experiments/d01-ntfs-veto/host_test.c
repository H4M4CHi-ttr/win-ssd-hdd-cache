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

/* A host-only pre-operation alternative. No driver registration changes. */
static FLT_PREOP_CALLBACK_STATUS FLTAPI preview_extension(PFLT_CALLBACK_DATA data,
    PCFLT_RELATED_OBJECTS related, PVOID *completion)
{
    const FLT_IO_PARAMETER_BLOCK *p = data->Iopb;
    if (p->MajorFunction == IRP_MJ_FILE_SYSTEM_CONTROL &&
        (p->MinorFunction == IRP_MN_USER_FS_REQUEST || p->MinorFunction == IRP_MN_KERNEL_CALL) &&
        p->Parameters.FileSystemControl.Common.FsControlCode == FSCTL_EXTEND_VOLUME) {
        /* A refusal has no reason to inspect a buffer or wait for a lock. */
        *completion = NULL;
        data->IoStatus.Status = STATUS_ACCESS_DENIED;
        data->IoStatus.Information = 0;
        return FLT_PREOP_COMPLETE;
    }
    return FakePre(data, related, completion);
}

/* FltMgr routing and the next recipient are synthetic. The original
 * registration supplies the major function. A different instance, a
 * teardown gap and physical-disk controls do not reach this callback. */
static int check_extension_preview(PCFLT_RELATED_OBJECTS bound)
{
    enum { Here, Other, Replaced, Detached };
    static const struct {
        int route;
        UCHAR major, minor;
        ULONG code, bytes;
        int visits, denied;
    } cases[] = {
        { Here, IRP_MJ_FILE_SYSTEM_CONTROL, IRP_MN_USER_FS_REQUEST, FSCTL_EXTEND_VOLUME, 8, 1, 1 },
        { Here, IRP_MJ_FILE_SYSTEM_CONTROL, IRP_MN_KERNEL_CALL, FSCTL_EXTEND_VOLUME, 8, 1, 1 },
        { Here, IRP_MJ_FILE_SYSTEM_CONTROL, IRP_MN_USER_FS_REQUEST, FSCTL_EXTEND_VOLUME, 0, 1, 1 },
        { Here, IRP_MJ_FILE_SYSTEM_CONTROL, IRP_MN_KERNEL_CALL, FSCTL_EXTEND_VOLUME, 7, 1, 1 },
        { Here, IRP_MJ_FILE_SYSTEM_CONTROL, IRP_MN_MOUNT_VOLUME, FSCTL_EXTEND_VOLUME, 8, 1, 0 },
        { Here, IRP_MJ_FILE_SYSTEM_CONTROL, IRP_MN_VERIFY_VOLUME, FSCTL_EXTEND_VOLUME, 8, 1, 0 },
        { Here, IRP_MJ_FILE_SYSTEM_CONTROL, IRP_MN_USER_FS_REQUEST, FSCTL_GET_NTFS_VOLUME_DATA, 0, 1, 0 },
        { Here, IRP_MJ_FILE_SYSTEM_CONTROL, IRP_MN_KERNEL_CALL, FSCTL_LOCK_VOLUME, 0, 1, 1 },
        { Here, IRP_MJ_FILE_SYSTEM_CONTROL, IRP_MN_USER_FS_REQUEST, FSCTL_DISMOUNT_VOLUME, 0, 1, 1 },
        { Here, IRP_MJ_DEVICE_CONTROL, 0, 0x0007c0d0, 0, 0, 0 }, /* disk GROW */
        { Other, IRP_MJ_FILE_SYSTEM_CONTROL, IRP_MN_USER_FS_REQUEST, FSCTL_EXTEND_VOLUME, 8, 0, 0 },
        { Replaced, IRP_MJ_FILE_SYSTEM_CONTROL, IRP_MN_KERNEL_CALL, FSCTL_EXTEND_VOLUME, 8, 0, 0 },
        { Detached, IRP_MJ_FILE_SYSTEM_CONTROL, IRP_MN_USER_FS_REQUEST, FSCTL_EXTEND_VOLUME, 8, 0, 0 },
    };
    assert(FakePre && Attached && bound->Instance && bound->Volume);
    FLT_OPERATION_REGISTRATION preview = Registration.OperationRegistration[0];
    preview.PreOperation = preview_extension;
    for (size_t i = 0; i < RTL_NUMBER_OF(cases); ++i) {
        const FLT_RELATED_OBJECTS at = {
            .Volume = cases[i].route == Other ? (PFLT_VOLUME)2 : bound->Volume,
            .Instance = cases[i].route == Replaced ? (PFLT_INSTANCE)3 : bound->Instance
        };
        LARGE_INTEGER sectors = { .QuadPart = 67584 }; /* 33 MiB at 512 bytes */
        FLT_IO_PARAMETER_BLOCK p = {0}, before;
        p.MajorFunction = cases[i].major;
        p.MinorFunction = cases[i].minor;
        /* For mount/verify deliberately place a colliding value in the
         * union. Only the common fields of control minors are meaningful. */
        p.Parameters.FileSystemControl.Buffered.FsControlCode = cases[i].code;
        p.Parameters.FileSystemControl.Buffered.InputBufferLength = cases[i].bytes;
        p.Parameters.FileSystemControl.Buffered.SystemBuffer = cases[i].bytes ? &sectors : NULL;
        FLT_CALLBACK_DATA data = {.Iopb = &p}, expected;
        data.IoStatus.Status = STATUS_SUCCESS;
        data.IoStatus.Information = 31;
        memcpy(&before, &p, sizeof(p));
        memcpy(&expected, &data, sizeof(data));
        PVOID context = NULL;
        int visits = 0, completions = 0, downstream = 0;
        FLT_PREOP_CALLBACK_STATUS result = FLT_PREOP_SUCCESS_NO_CALLBACK;
        if (cases[i].route != Detached && at.Instance == bound->Instance &&
            at.Volume == bound->Volume && p.MajorFunction == preview.MajorFunction) {
            ++visits;
            context = (PVOID)1;
            result = preview.PreOperation(&data, &at, &context);
        }
        if (result == FLT_PREOP_COMPLETE) ++completions;
        else if (result == FLT_PREOP_SUCCESS_NO_CALLBACK) ++downstream;
        if (cases[i].denied) {
            expected.IoStatus.Status = STATUS_ACCESS_DENIED;
            expected.IoStatus.Information = 0;
        }
        if (visits != cases[i].visits || completions != cases[i].denied ||
            downstream != 1 - cases[i].denied || context ||
            memcmp(&p, &before, sizeof(p)) || memcmp(&data, &expected, sizeof(data)) ||
            sectors.QuadPart != 67584) {
            fprintf(stderr, "extension case %zu: visits=%d completions=%d downstream=%d\n",
                    i, visits, completions, downstream);
            return 0;
        }
    }
    return 1;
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
    FLT_RELATED_OBJECTS bound = {.Volume = (PFLT_VOLUME)1, .Instance = (PFLT_INSTANCE)2};
    assert(Registration.InstanceSetupCallback(&bound, FLTFL_INSTANCE_SETUP_MANUAL_ATTACHMENT,
        FILE_DEVICE_DISK_FILE_SYSTEM, FLT_FSTYPE_NTFS) == STATUS_SUCCESS);
    if (!check_extension_preview(&bound)) return 3;
    D01Teardown(&bound, FLTFL_INSTANCE_TEARDOWN_MANUAL);
    assert(NT_SUCCESS(D01Unload(0)));
    assert(FakeEndCount==1 && !FakeEndLost);
    puts("D01 extension preview: local denial and routing controls matched");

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
