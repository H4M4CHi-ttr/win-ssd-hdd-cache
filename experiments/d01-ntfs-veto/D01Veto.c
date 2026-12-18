/* D01 guest-only negative control. ADR-021. No caching, payload access or queues. */
#if defined(_MSC_VER)
// The WDK's aligned FLT_PARAMETERS members deliberately add padding.
#pragma warning(push)
#pragma warning(disable:4324)
#endif
#include <fltKernel.h>
#if defined(_MSC_VER)
#pragma warning(pop)
#endif

DRIVER_INITIALIZE DriverEntry;
#define EVENT_CAP 1024
#define NAME_CAP 96
#if (defined(D01_LAB_WITNESS) || defined(D01_LAB_PASS) || defined(D01_LAB_LIFECYCLE)) && !defined(D01_LAB_EXTEND)
#error Extension roles require D01_LAB_EXTEND
#endif
#if defined(D01_LAB_PASS) && defined(D01_LAB_WITNESS)
#error Select only one role per binary
#endif
#ifdef D01_LAB_WITNESS
static const GUID Provider = {0x49c0b2d8,0x64e8,0x4868,{0x86,0x23,0x4c,0x67,0x28,0x4a,0x12,0x1d}};
#else
static const GUID Provider = {0x9c5fdaae,0x9bd4,0x44ac,{0x96,0xcd,0xf6,0xa4,0x73,0x8f,0x3d,0xb3}};
#endif
#ifdef D01_LAB_EXTEND
_Static_assert(FSCTL_EXTEND_VOLUME == 0x900f0, "volume control");
#ifdef D01_LAB_LIFECYCLE
enum { ExtensionVersion = 2 };
#else
enum { ExtensionVersion = 1 };
#endif
#if defined(D01_LAB_WITNESS)
static const EVENT_DESCRIPTOR Descriptor = {5,ExtensionVersion,0,4,0,0,1};
#elif defined(D01_LAB_PASS)
static const EVENT_DESCRIPTOR Descriptor = {6,ExtensionVersion,0,4,0,0,1};
#else
static const EVENT_DESCRIPTOR Descriptor = {4,ExtensionVersion,0,4,0,0,1};
#endif
#else
static const EVENT_DESCRIPTOR Descriptor = {3,1,0,4,0,0,1};
#endif
static PFLT_FILTER Registered;
static REGHANDLE Logger;
static WCHAR GuidBuffer[NAME_CAP], DeviceBuffer[NAME_CAP];
static UNICODE_STRING ExpectedGuid, ExpectedDevice;
static volatile LONG Attached, Lost;
static volatile LONG64 Next;

enum { Start = 1, Bind, Pass, Deny, TearDown, End };
#ifdef D01_LAB_LIFECYCLE
enum { UnloadEnter = 7, UnregisterBegin, UnregisterReturn };
#endif
typedef struct {
    LONG64 Sequence;
    ULONG Kind, Minor, Code, Status, Lost;
#ifdef D01_LAB_EXTEND
    ULONG DeclaredExtendBytes;
#else
    ULONG Reserved;
#endif
} D01Event;
_Static_assert(sizeof(D01Event) == 32 && sizeof(WCHAR) == 2, "private scalar event");
_Static_assert(FSCTL_LOCK_VOLUME == 0x90018 && FSCTL_DISMOUNT_VOLUME == 0x90020, "FSCTLs");

/* Only scalar copies enter ETW. The terminal sequence counts suppressed
 * records, too. Recording failure must never let a blocked FSCTL pass. */
#ifdef D01_LAB_EXTEND
static void RecordLength(ULONG kind, ULONG minor, ULONG code, NTSTATUS status, ULONG declared)
#else
static void Record(ULONG kind, ULONG minor, ULONG code, NTSTATUS status)
#endif
{
    EVENT_DATA_DESCRIPTOR descriptor;
    D01Event event;
    event.Sequence = InterlockedIncrement64(&Next);
    if ((event.Sequence > EVENT_CAP && kind != End) || !EtwEventEnabled(Logger, &Descriptor)) {
        InterlockedExchange(&Lost, 1);
        return;
    }
    event.Kind = kind;
    event.Minor = minor;
    event.Code = code;
    event.Status = (ULONG)status;
    event.Lost = (ULONG)InterlockedCompareExchange(&Lost, 0, 0);
#ifdef D01_LAB_EXTEND
    event.DeclaredExtendBytes = declared;
#else
    event.Reserved = 0;
#endif
    EventDataDescCreate(&descriptor, &event, sizeof(event));
    if (EtwWrite(Logger, &Descriptor, NULL, 1, &descriptor) != STATUS_SUCCESS)
        InterlockedExchange(&Lost, 1);
}

#ifdef D01_LAB_EXTEND
static void Record(ULONG kind, ULONG minor, ULONG code, NTSTATUS status)
{
    RecordLength(kind, minor, code, status, 0);
}
#endif

/* PASSIVE_LEVEL, once before registration. No pointer into the registry
 * result escapes. Reject embedded terminators and truncated values. */
static BOOLEAN ReadName(HANDLE key, PCWSTR name, PWCHAR buffer, PUNICODE_STRING result)
{
    union {
        KEY_VALUE_PARTIAL_INFORMATION Info;
        WCHAR Storage[NAME_CAP + 16];
    } value;
    UNICODE_STRING entry;
    ULONG got = 0;
    RtlInitUnicodeString(&entry, name);
    if (ZwQueryValueKey(key, &entry, KeyValuePartialInformation, &value, sizeof(value), &got) != STATUS_SUCCESS
        || value.Info.Type != REG_SZ || value.Info.DataLength < 2 * sizeof(WCHAR)
        || value.Info.DataLength > NAME_CAP * sizeof(WCHAR)
        || value.Info.DataLength % sizeof(WCHAR) != 0
        || got < FIELD_OFFSET(KEY_VALUE_PARTIAL_INFORMATION, Data) + value.Info.DataLength) return FALSE;
    RtlCopyMemory(buffer, value.Info.Data, value.Info.DataLength);
    if (buffer[value.Info.DataLength / sizeof(WCHAR) - 1] != 0) return FALSE;
    RtlInitUnicodeString(result, buffer);
    return result->Length + sizeof(WCHAR) == value.Info.DataLength;
}

static BOOLEAN ReadBinding(PDRIVER_OBJECT driver)
{
    HANDLE key;
    GUID actual;
    UNICODE_STRING guidSuffix;
    UNICODE_STRING prefix = RTL_CONSTANT_STRING(L"\\??\\Volume");
    UNICODE_STRING nt = RTL_CONSTANT_STRING(L"\\Device\\HarddiskVolume");
    if (IoOpenDriverRegistryKey(driver, DriverRegKeySharedPersistentState, KEY_QUERY_VALUE, 0, &key) != STATUS_SUCCESS)
        return FALSE;
    BOOLEAN ok = ReadName(key, L"D01VolumeGuid", GuidBuffer, &ExpectedGuid)
        && ReadName(key, L"D01VolumeName", DeviceBuffer, &ExpectedDevice);
    ZwClose(key);
    if (!ok || !RtlPrefixUnicodeString(&prefix, &ExpectedGuid, TRUE)
        || !RtlPrefixUnicodeString(&nt, &ExpectedDevice, TRUE)
        || ExpectedGuid.Length != prefix.Length + 38 * sizeof(WCHAR)
        || ExpectedDevice.Length <= nt.Length) return FALSE;
    RtlInitUnicodeString(&guidSuffix, GuidBuffer + prefix.Length / sizeof(WCHAR));
    if (RtlGUIDFromString(&guidSuffix, &actual) != STATUS_SUCCESS) return FALSE;
    for (ULONG i = nt.Length / sizeof(WCHAR); i < ExpectedDevice.Length / sizeof(WCHAR); ++i)
        if (DeviceBuffer[i] < L'0' || DeviceBuffer[i] > L'9') return FALSE;
    return TRUE;
}

/* Setup is PASSIVE_LEVEL. Only explicit attachment to a mounted volume
 * reaches the GUID lookup. Never retain FltMgr pointers or re-arm on detach. */
static NTSTATUS FLTAPI D01Setup(PCFLT_RELATED_OBJECTS objects, FLT_INSTANCE_SETUP_FLAGS flags,
                                DEVICE_TYPE type, FLT_FILESYSTEM_TYPE fs)
{
    union {
        FLT_VOLUME_PROPERTIES Properties;
        UCHAR Storage[1024];
    } volume;
    ULONG length = 0;
    WCHAR guidStorage[NAME_CAP], nameStorage[NAME_CAP];
    UNICODE_STRING guid = {0, sizeof(guidStorage), guidStorage};
    UNICODE_STRING name = {0, sizeof(nameStorage), nameStorage};
    if (flags != FLTFL_INSTANCE_SETUP_MANUAL_ATTACHMENT ||
        type != FILE_DEVICE_DISK_FILE_SYSTEM || fs != FLT_FSTYPE_NTFS ||
        KeGetCurrentIrql() != PASSIVE_LEVEL ||
        InterlockedCompareExchange(&Attached, 0, 0) != 0) return STATUS_FLT_DO_NOT_ATTACH;
    if (FltGetVolumeProperties(objects->Volume, &volume.Properties, sizeof(volume), &length) != STATUS_SUCCESS
        || length < sizeof(FLT_VOLUME_PROPERTIES)
        || (volume.Properties.DeviceObjectFlags & DO_SYSTEM_BOOT_PARTITION) != 0
        || (volume.Properties.DeviceCharacteristics & FILE_REMOTE_DEVICE) != 0
        || volume.Properties.SectorSize != 512
        || FltGetVolumeName(objects->Volume, &name, NULL) != STATUS_SUCCESS
        || !RtlEqualUnicodeString(&name, &ExpectedDevice, TRUE)
        || FltGetVolumeGuidName(objects->Volume, &guid, NULL) != STATUS_SUCCESS
        || !RtlEqualUnicodeString(&guid, &ExpectedGuid, TRUE)
        || InterlockedCompareExchange(&Attached, 1, 0) != 0) return STATUS_FLT_DO_NOT_ATTACH;
    Record(Bind, 0, 0, STATUS_SUCCESS);
    return Lost ? STATUS_FLT_DO_NOT_ATTACH : STATUS_SUCCESS;
}

/* Resident pre-op. FltMgr owns the data. Do not examine the FSCTL union
 * for a mount/verify IRP. Only IoStatus changes, no post-op or late access. */
static FLT_PREOP_CALLBACK_STATUS FLTAPI D01Pre(PFLT_CALLBACK_DATA data,
    PCFLT_RELATED_OBJECTS objects, PVOID *completion)
{
    UNREFERENCED_PARAMETER(objects);
    *completion = NULL;
    const UCHAR minor = data->Iopb->MinorFunction;
    if (minor == IRP_MN_USER_FS_REQUEST || minor == IRP_MN_KERNEL_CALL) {
        const ULONG code = data->Iopb->Parameters.FileSystemControl.Common.FsControlCode;
#if defined(D01_LAB_WITNESS) || defined(D01_LAB_PASS)
        /* Receipt only, including LOCK and DISMOUNT. Never read the input
         * buffer. A pass is not evidence that a lower layer accepted it. */
        const ULONG size = code == FSCTL_EXTEND_VOLUME
            ? data->Iopb->Parameters.FileSystemControl.Common.InputBufferLength : 0;
        RecordLength(Pass, minor, code, STATUS_SUCCESS, size);
#else
#ifdef D01_LAB_EXTEND
        if (code == FSCTL_EXTEND_VOLUME) {
            const ULONG size = data->Iopb->Parameters.FileSystemControl.Common.InputBufferLength;
            data->IoStatus.Status = STATUS_ACCESS_DENIED;
            data->IoStatus.Information = 0;
            RecordLength(Deny, minor, code, STATUS_ACCESS_DENIED, size);
            return FLT_PREOP_COMPLETE;
        }
#endif
        if (code == FSCTL_LOCK_VOLUME || code == FSCTL_DISMOUNT_VOLUME) {
            data->IoStatus.Status = STATUS_ACCESS_DENIED;
            data->IoStatus.Information = 0;
            Record(Deny, minor, code, STATUS_ACCESS_DENIED);
            return FLT_PREOP_COMPLETE;
        }
        Record(Pass, minor, code, STATUS_SUCCESS);
#endif
    } else {
        Record(Pass, minor, 0, STATUS_SUCCESS);
    }
    return FLT_PREOP_SUCCESS_NO_CALLBACK;
}

static VOID FLTAPI D01Teardown(PCFLT_RELATED_OBJECTS objects, FLT_INSTANCE_TEARDOWN_FLAGS flags)
{
    UNREFERENCED_PARAMETER(objects);
    Record(TearDown, 0, flags, STATUS_SUCCESS);
}

static NTSTATUS FLTAPI D01Unload(FLT_FILTER_UNLOAD_FLAGS flags)
{
#ifdef D01_LAB_LIFECYCLE
    Record(UnloadEnter, 0, flags, STATUS_SUCCESS);
    Record(UnregisterBegin, 0, 0, STATUS_SUCCESS);
#else
    UNREFERENCED_PARAMETER(flags);
#endif
    FltUnregisterFilter(Registered);
#ifdef D01_LAB_LIFECYCLE
    Record(UnregisterReturn, 0, 0, STATUS_SUCCESS);
#endif
    Record(End, 0, 0, STATUS_SUCCESS);
    (void)EtwUnregister(Logger);
    return STATUS_SUCCESS;
}

static const FLT_OPERATION_REGISTRATION Operations[] = {
    {IRP_MJ_FILE_SYSTEM_CONTROL, 0, D01Pre, NULL, NULL},
    {IRP_MJ_OPERATION_END, 0, NULL, NULL, NULL}
};
static const FLT_REGISTRATION Registration = {
    .Size = sizeof(FLT_REGISTRATION), .Version = FLT_REGISTRATION_VERSION,
    .OperationRegistration = Operations, .FilterUnloadCallback = D01Unload,
    .InstanceSetupCallback = D01Setup, .InstanceTeardownStartCallback = D01Teardown
};

NTSTATUS DriverEntry(PDRIVER_OBJECT driver, PUNICODE_STRING registryPath)
{
    UNREFERENCED_PARAMETER(registryPath);
    if (!ReadBinding(driver)) return STATUS_INVALID_PARAMETER;
    NTSTATUS status = EtwRegister(&Provider, NULL, NULL, &Logger);
    if (!NT_SUCCESS(status)) return status;
    Record(Start, 0, 0, STATUS_SUCCESS);
    status = Lost ? STATUS_UNSUCCESSFUL : FltRegisterFilter(driver, &Registration, &Registered);
    if (NT_SUCCESS(status)) {
        status = FltStartFiltering(Registered);
        if (NT_SUCCESS(status)) return status;
        FltUnregisterFilter(Registered);
    }
    (void)EtwUnregister(Logger);
    return status;
}
