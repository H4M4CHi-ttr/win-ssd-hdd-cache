/* D01 private hold variant. One IRP, no storage access or cache. */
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
static const GUID Provider = {0x9c5fdaae,0x9bd4,0x44ac,{0x96,0xcd,0xf6,0xa4,0x73,0x8f,0x3d,0xb3}};
static const EVENT_DESCRIPTOR Descriptor = {3,2,0,4,0,0,1};
static PFLT_FILTER Registered;
static REGHANDLE Logger;
static WCHAR GuidBuffer[NAME_CAP], DeviceBuffer[NAME_CAP];
static UNICODE_STRING ExpectedGuid, ExpectedDevice;
static volatile LONG Attached, Lost;
static ULONG OwnerPid, Cookie;
static volatile LONG64 Next;

enum { Start = 1, Bind, Pass, Deny, TearDown, End, NoticeBegin, Offer, Queued,
       NoticeDone, Taken, Forward, Reply, Local, Invalid };
typedef struct {
    LONG64 Sequence;
    ULONG Kind, Minor, Code, Status, Lost, Cookie, Bytes, Reserved;
} D01Event;
_Static_assert(sizeof(D01Event) == 40 && sizeof(WCHAR) == 2, "private event v2");
_Static_assert(FSCTL_LOCK_VOLUME == 0x90018 && FSCTL_DISMOUNT_VOLUME == 0x90020, "FSCTLs");

/* Only scalar copies enter ETW. The terminal sequence counts suppressed
 * records, too. Recording failure must never let either blocked FSCTL pass. */
static void Sized(ULONG kind, ULONG minor, ULONG code, NTSTATUS status, ULONG_PTR bytes)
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
    event.Cookie = Cookie;
    event.Bytes = bytes > MAXULONG ? MAXULONG : (ULONG)bytes;
    event.Reserved = 0;
    EventDataDescCreate(&descriptor, &event, sizeof(event));
    if (EtwWrite(Logger, &Descriptor, NULL, 1, &descriptor) != STATUS_SUCCESS)
        InterlockedExchange(&Lost, 1);
}

static void Record(ULONG kind, ULONG minor, ULONG code, NTSTATUS status)
{
    Sized(kind, minor, code, status, 0);
}

#include "hold.h"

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

static BOOLEAN ReadOwner(HANDLE key)
{
    WCHAR text[NAME_CAP];
    UNICODE_STRING value;
    ULONG parts[2] = {0,0};
    if (!ReadName(key, L"D01HoldMatch", text, &value) || value.Length != 14*sizeof(WCHAR)) return FALSE;
    for (ULONG i=0; i<14; ++i) {
        ULONG digit = (ULONG)text[i];
        if (digit >= '0' && digit <= '9') digit -= '0';
        else if (digit >= 'A' && digit <= 'F') digit = digit - 'A' + 10;
        else return FALSE;
        ULONG part = i < 8 ? 0u : 1u;
        parts[part] = parts[part] * 16 + digit;
    }
    OwnerPid = parts[0];
    Cookie = parts[1];
    return OwnerPid > 4 && Cookie != 0;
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
        && ReadName(key, L"D01VolumeName", DeviceBuffer, &ExpectedDevice)
        && ReadOwner(key);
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
    return !Lost && InitGate(objects->Instance) ? STATUS_SUCCESS : STATUS_FLT_DO_NOT_ATTACH;
}

/* No FSCTL union access for mount/verify. Only the bound query may pend. */
static FLT_PREOP_CALLBACK_STATUS FLTAPI D01Pre(PFLT_CALLBACK_DATA data,
    PCFLT_RELATED_OBJECTS objects, PVOID *completion)
{
    UNREFERENCED_PARAMETER(objects);
    *completion = NULL;
    const UCHAR minor = data->Iopb->MinorFunction;
    if (minor == IRP_MN_USER_FS_REQUEST || minor == IRP_MN_KERNEL_CALL) {
        const ULONG code = data->Iopb->Parameters.FileSystemControl.Common.FsControlCode;
        if (code == FSCTL_LOCK_VOLUME || code == FSCTL_DISMOUNT_VOLUME) {
            data->IoStatus.Status = STATUS_ACCESS_DENIED;
            data->IoStatus.Information = 0;
            Record(Deny, minor, code, STATUS_ACCESS_DENIED);
            return FLT_PREOP_COMPLETE;
        }
        if (minor == IRP_MN_USER_FS_REQUEST && code == D01_CTL &&
            data->Iopb->Parameters.FileSystemControl.Common.InputBufferLength == 0 &&
            data->Iopb->Parameters.FileSystemControl.Common.OutputBufferLength == QUERY_LENGTH &&
            EligibleCaller(data)) return Hold(data);
        Record(Pass, minor, code, STATUS_SUCCESS);
    } else {
        Record(Pass, minor, 0, STATUS_SUCCESS);
    }
    return FLT_PREOP_SUCCESS_NO_CALLBACK;
}

static VOID FLTAPI D01Teardown(PCFLT_RELATED_OBJECTS objects, FLT_INSTANCE_TEARDOWN_FLAGS flags)
{
    UNREFERENCED_PARAMETER(objects);
    CloseGate();
    Record(TearDown, 0, flags, STATUS_SUCCESS);
}

static NTSTATUS FLTAPI D01Unload(FLT_FILTER_UNLOAD_FLAGS flags)
{
    UNREFERENCED_PARAMETER(flags);
    FltUnregisterFilter(Registered);
    Record(End, 0, 0, STATUS_SUCCESS);
    (void)EtwUnregister(Logger);
    return STATUS_SUCCESS;
}

static const FLT_OPERATION_REGISTRATION Operations[] = {
    {IRP_MJ_FILE_SYSTEM_CONTROL, 0, D01Pre, Observe, NULL},
    {IRP_MJ_DIRECTORY_CONTROL, 0, Notice, Observe, NULL},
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
