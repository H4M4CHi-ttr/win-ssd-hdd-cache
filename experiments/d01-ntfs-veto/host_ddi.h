/* Controlled host substitutes use the pinned WDK structures. No driver load. */
#pragma warning(push)
#pragma warning(disable:4324)
#include <fltKernel.h>
#pragma warning(pop)
#include <assert.h>
#include <stdio.h>

static PCWSTR FakeVolume, FakeDevice;
static PFLT_PRE_OPERATION_CALLBACK FakePre;
static ULONG FakeLast[8];
static int FakeParametersOk, FakeStartFails, FakeRegistered, FakeProvider, FakeBoot;
static int FakeLookups, FakeEvents, FakeDenied, FakeEndCount, FakeEndLost, FakeLogFails;
static void Name(PUNICODE_STRING u, PCWSTR p) {
    u->Buffer = (PWCHAR)p;
    u->Length = (USHORT)(wcslen(p) * sizeof(WCHAR));
    u->MaximumLength = u->Length + 2;
}
static BOOLEAN Prefix(PCUNICODE_STRING p, PCUNICODE_STRING n, BOOLEAN fold) {
    assert(fold);
    return p->Length <= n->Length && !memcmp(p->Buffer,n->Buffer,p->Length);
}
static NTSTATUS Parameters(PDRIVER_OBJECT driver, DRIVER_REGKEY_TYPE type, ACCESS_MASK access,
                           ULONG flags, PHANDLE out) {
    assert(driver && type == DriverRegKeySharedPersistentState && access == KEY_QUERY_VALUE && flags == 0);
    *out = (HANDLE)1;
    return FakeParametersOk ? STATUS_SUCCESS : STATUS_ACCESS_DENIED;
}
static NTSTATUS ReadValue(HANDLE key, PCUNICODE_STRING name, KEY_VALUE_INFORMATION_CLASS type,
                          PVOID value, ULONG bytes, PULONG got) {
    PKEY_VALUE_PARTIAL_INFORMATION info = value;
    assert(key && type == KeyValuePartialInformation);
    PCWSTR p = wcscmp(name->Buffer,L"D01VolumeName")==0 ? FakeDevice : FakeVolume;
    info->Type = REG_SZ;
    info->DataLength = (ULONG)(sizeof(WCHAR)*(wcslen(p)+1));
    *got = FIELD_OFFSET(KEY_VALUE_PARTIAL_INFORMATION,Data)+info->DataLength;
    if (*got > bytes) return STATUS_BUFFER_TOO_SMALL;
    memcpy(info->Data,p,info->DataLength);
    return STATUS_SUCCESS;
}
static NTSTATUS Lookup(PFLT_VOLUME v, PUNICODE_STRING name, PULONG size, PCWSTR text) {
    ++FakeLookups;
    assert(v && !size);
    size_t n = wcslen(text)*sizeof(WCHAR);
    if (n > name->MaximumLength) return STATUS_BUFFER_TOO_SMALL;
    memcpy(name->Buffer,text,n);
    name->Length=(USHORT)n;
    return STATUS_SUCCESS;
}
static NTSTATUS Properties(PFLT_VOLUME v,PFLT_VOLUME_PROPERTIES info,ULONG bytes,PULONG length) {
    assert(v && bytes >= sizeof(*info));
    ++FakeLookups;
    RtlZeroMemory(info,sizeof(*info));
    *length = sizeof(*info);
    info->DeviceObjectFlags=FakeBoot ? DO_SYSTEM_BOOT_PARTITION : 0;
    info->SectorSize=512;
    return STATUS_SUCCESS;
}
static NTSTATUS Register(PDRIVER_OBJECT obj, const FLT_REGISTRATION *r, PFLT_FILTER *f) {
    assert(obj && r->Size==sizeof(*r) && r->OperationRegistration[0].MajorFunction==IRP_MJ_FILE_SYSTEM_CONTROL);
    assert(!r->OperationRegistration[0].PostOperation && r->OperationRegistration[1].MajorFunction==IRP_MJ_OPERATION_END);
    assert(r->InstanceSetupCallback && r->FilterUnloadCallback && r->InstanceTeardownStartCallback);
    FakePre = r->OperationRegistration[0].PreOperation;
    assert(FakePre);
    *f=(PFLT_FILTER)1;FakeRegistered=1;
    return STATUS_SUCCESS;
}
static NTSTATUS Subscribe(const GUID *id,PVOID cb,PVOID context,PREGHANDLE handle) {
    assert(id && !cb && !context && !FakeProvider);
    *handle=1;FakeProvider=1;return STATUS_SUCCESS;
}
static NTSTATUS Event(REGHANDLE handle,PCEVENT_DESCRIPTOR desc,const GUID *activity,
                      ULONG count,PEVENT_DATA_DESCRIPTOR data) {
    assert(FakeProvider && handle && !activity && count==1);
#ifdef D01_LAB_LIFECYCLE
    assert(desc->Version==2);
#else
    assert(desc->Version==1);
#endif
#if defined(D01_LAB_WITNESS)
    assert(desc->Id==5);
#elif defined(D01_LAB_PASS)
    assert(desc->Id==6);
#elif defined(D01_LAB_EXTEND)
    assert(desc->Id==4);
#else
    assert(desc->Id==3);
#endif
    ULONG v[8];
    assert(data->Size==sizeof(v));
    memcpy(v,(const void*)(ULONG_PTR)data->Ptr,sizeof(v));
    if(FakeLogFails)return STATUS_UNSUCCESSFUL;
    memcpy(FakeLast, v, sizeof(v));
    if(v[2]==4) {
        assert(v[5]==(ULONG)STATUS_ACCESS_DENIED);
        ++FakeDenied;
    } else if(v[2]==6) {
        assert(!FakeRegistered);
        ++FakeEndCount;
        FakeEndLost=v[6]!=0;
    }
    ++FakeEvents;return STATUS_SUCCESS;
}
#define IoOpenDriverRegistryKey Parameters
#define ZwQueryValueKey ReadValue
#define ZwClose(key) ((void)(key))
#define RtlInitUnicodeString Name
#define RtlPrefixUnicodeString Prefix
#define RtlEqualUnicodeString(a,b,c) ((a)->Length==(b)->Length && Prefix(a,b,c))
#define RtlGUIDFromString(a,b) ((void)(b), (a)->Length==76 ? STATUS_SUCCESS : STATUS_INVALID_PARAMETER)
#define FltGetVolumeProperties Properties
#define FltGetVolumeGuidName(v,n,s) Lookup(v,n,s,FakeVolume)
#define FltGetVolumeName(v,n,s) Lookup(v,n,s,FakeDevice)
#define FltRegisterFilter Register
#define FltUnregisterFilter(f) ((void)(f), FakePre=NULL, FakeRegistered=0)
#define FltStartFiltering(f) ((void)(f), FakeStartFails ? STATUS_UNSUCCESSFUL : STATUS_SUCCESS)
#define KeGetCurrentIrql() PASSIVE_LEVEL
#define EtwEventEnabled(a,b) ((void)(a),(void)(b),FakeProvider)
#define EtwRegister Subscribe
#define EtwUnregister(h) ((void)(h), FakeProvider=0)
#define EtwWrite Event
