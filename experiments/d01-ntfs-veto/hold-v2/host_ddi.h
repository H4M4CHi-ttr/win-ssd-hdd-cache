/* Controlled host substitutes use the pinned WDK structures. No driver load. */
#pragma warning(push)
#pragma warning(disable:4324)
#include <fltKernel.h>
#pragma warning(pop)
#include <assert.h>
#include <stdio.h>

static PCWSTR FakeVolume, FakeDevice;
static PFLT_PRE_OPERATION_CALLBACK FakePre;
static ULONG FakeLast[10];
static ULONG FakeHistory[32][10];
static int OfferInNotice;
static ULONG FailEventKind;
static void InjectOffer(void);
static PCWSTR FakeOwner = L"00000031010203";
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
    PCWSTR p = wcscmp(name->Buffer,L"D01VolumeName")==0 ? FakeDevice :
               wcscmp(name->Buffer,L"D01HoldMatch")==0 ? FakeOwner : FakeVolume;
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
    assert(r->OperationRegistration[0].PostOperation && r->OperationRegistration[1].MajorFunction==IRP_MJ_DIRECTORY_CONTROL && r->OperationRegistration[2].MajorFunction==IRP_MJ_OPERATION_END);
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
    assert(FakeProvider && handle && desc->Id==3 && desc->Version==2 && !activity && count==1);
    ULONG v[10];
    assert(data->Size==sizeof(v));
    memcpy(v,(const void*)(ULONG_PTR)data->Ptr,sizeof(v));
    if(FakeLogFails || (FailEventKind && v[2] == FailEventKind))return STATUS_UNSUCCESSFUL;
    if(v[2]==10 && OfferInNotice) { OfferInNotice=0; InjectOffer(); }
    assert((size_t)FakeEvents < RTL_NUMBER_OF(FakeHistory));
    memcpy(FakeHistory[FakeEvents], v, sizeof(v));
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

/* Host substitutes, no registration or system I/O. Drive each callback in the
 * same order an individual CBDQ actor may observe under its lock. */
static int Locked, Disabled, Rundown, RemovesHeld, Timers, Armed, Cancelled, WErr, Late,
           InsertError, InlineCancel, WorkEarly, WorkOwned, WorkPosted, Completes, Sends,
           TimerFails, AllocFails, LogDrops, TimerInside, NoticeDuringInsert, FaultAfterClaim;
static ULONG Pid=49;
static ULONGLONG Time;
static PEXT_CALLBACK Expiry;
static PFLT_GENERIC_WORKITEM_ROUTINE Runner;
static PFLT_CALLBACK_DATA Request;
static NTSTATUS FinalStatus;
static PVOID PostContext;
static VOID NotifyInRace(void);
static NTSTATUS FakeInit(PFLT_INSTANCE instance,PFLT_CALLBACK_DATA_QUEUE q,
 PFLT_CALLBACK_DATA_QUEUE_INSERT_IO ins,PFLT_CALLBACK_DATA_QUEUE_REMOVE_IO remove_fn,
 PFLT_CALLBACK_DATA_QUEUE_PEEK_NEXT_IO peek,PFLT_CALLBACK_DATA_QUEUE_ACQUIRE enter,
 PFLT_CALLBACK_DATA_QUEUE_RELEASE leave,PFLT_CALLBACK_DATA_QUEUE_COMPLETE_CANCELED_IO cancel)
{
    assert(instance && q);
    q->InsertIo=ins; q->RemoveIo=remove_fn; q->PeekNextIo=peek;
    q->Acquire=enter; q->Release=leave; q->CompleteCanceledIo=cancel;
    return STATUS_SUCCESS;
}
static VOID FakeAcquire(PKIRQL old) { assert(!Locked); *old=0; Locked=1; }
static VOID FakeRelease(KIRQL old) { assert(Locked && old==0); Locked=0; }
static PFLT_CALLBACK_DATA FakeRemove(PFLT_CALLBACK_DATA_QUEUE q,PVOID ctx) {
    KIRQL old;
    assert(!ctx);
    q->Acquire(q,&old);
    PFLT_CALLBACK_DATA p=q->PeekNextIo(q,NULL,ctx);
    if(p) {
        assert(p==Request && !q->PeekNextIo(q,p,ctx));
        q->RemoveIo(q,p);
        assert(!q->PeekNextIo(q,NULL,ctx));
    }
    q->Release(q,old);
    if(p && FaultAfterClaim) {
        if(FaultAfterClaim==1) Cancelled=1;
        if(FaultAfterClaim==2) Time+=10000000;
        if(FaultAfterClaim==3) Late=1;
    }
    return p;
}
static void FakeCancel(PFLT_CALLBACK_DATA_QUEUE q) {
    PFLT_CALLBACK_DATA p=FakeRemove(q,NULL);
    if(p)q->CompleteCanceledIo(q,p);
}
static NTSTATUS FakeInsert(PFLT_CALLBACK_DATA_QUEUE q,PFLT_CALLBACK_DATA d,
 PFLT_CALLBACK_DATA_QUEUE_IO_CONTEXT io,PVOID ctx)
{
    assert(!io && ctx && d==Request);
    if(Disabled||InsertError)return STATUS_FLT_DELETING_OBJECT;
    if(NoticeDuringInsert==1)NotifyInRace();
    KIRQL old;
    q->Acquire(q,&old);
    NTSTATUS status=q->InsertIo(q,d,ctx);
    q->Release(q,old);
    if(InlineCancel && NT_SUCCESS(status))FakeCancel(q);
    if(NoticeDuringInsert==2)NotifyInRace();
    return status;
}
static PEX_TIMER FakeTimer(PEXT_CALLBACK cb,PVOID ctx,ULONG attr) {
    assert(!ctx && !attr && cb && !Timers);
    if(TimerFails)return NULL;
    Expiry=cb; Timers++;return (PEX_TIMER)4;
}
static BOOLEAN FakeArm(PEX_TIMER t,LONGLONG due,LONGLONG period,PVOID options) {
    assert(Locked && Timers==1 && t && due==-10000000 && !period && !options && !Armed);
    Armed=1;return FALSE;
}
static BOOLEAN FakeDelete(PEX_TIMER t,BOOLEAN cancel,BOOLEAN wait,PVOID ctx) {
    assert(!Locked && Timers==1 && t && cancel && wait && !ctx && Disabled);
    if(TimerInside && Armed)Expiry(t,NULL);
    Timers=Armed=0;return FALSE;
}
static PFLT_GENERIC_WORKITEM FakeWorkItem(void) {
    if(AllocFails)return NULL;
    assert(!WorkOwned);++WorkOwned; return (PFLT_GENERIC_WORKITEM)2;
}
static VOID FakeReleaseWork(PFLT_GENERIC_WORKITEM w) {
    assert(w==(PFLT_GENERIC_WORKITEM)2 && WorkOwned==1);--WorkOwned;
}
static void RunWorker(void) {
    if(!Runner)return;
    PFLT_GENERIC_WORKITEM_ROUTINE w=Runner;
    Runner=NULL;
    assert(FakeProvider);
    w((PFLT_GENERIC_WORKITEM)2,(PVOID)1,NULL);
}
static NTSTATUS FakePost(PFLT_GENERIC_WORKITEM w,PVOID obj,PFLT_GENERIC_WORKITEM_ROUTINE run,
 WORK_QUEUE_TYPE kind,PVOID ctx) {
    assert(!Locked && !Runner && obj==(PVOID)1 && w==(PVOID)2 && kind==DelayedWorkQueue && !ctx);
    if(WErr)return STATUS_INSUFFICIENT_RESOURCES;
    ++WorkPosted; Runner=run;
    if(WorkEarly)RunWorker();
    return STATUS_SUCCESS;
}
static VOID FakeComplete(PFLT_CALLBACK_DATA data, FLT_PREOP_CALLBACK_STATUS decision, PVOID ctx) {
    assert(!Locked && data==Request && !Completes && !RemovesHeld);
    if(decision==FLT_PREOP_SUCCESS_WITH_CALLBACK){
        ++Sends;assert(ctx && !Cancelled);
    }else{
        assert(decision==FLT_PREOP_COMPLETE && !ctx && data->IoStatus.Information==0);
        assert(!NT_SUCCESS(data->IoStatus.Status));
    }
    ++Completes;FinalStatus=data->IoStatus.Status;PostContext=ctx;
}
static BOOLEAN RefTake(void){if(Rundown)return FALSE;++RemovesHeld;return TRUE;}
static void RefEnd(void){assert(!RemovesHeld);Rundown=1;}
static void SignalClosing(void);
static BOOLEAN WasCancelled(PFLT_CALLBACK_DATA p){assert(p==Request);if(Late)SignalClosing();return (BOOLEAN)Cancelled;}
#undef KeAcquireSpinLock
#undef KeQueryInterruptTime
#define KeInitializeSpinLock(s) ((void)(s))
#define KeAcquireSpinLock(s,k) ((void)(s),FakeAcquire(k))
#define KeReleaseSpinLock(s,k) ((void)(s),FakeRelease(k))
#define KeQueryInterruptTime() Time
#define FltGetRequestorProcessId(d) ((void)(d),Pid)
#define FltCbdqInitialize FakeInit
#define FltCbdqInsertIo FakeInsert
#define FltCbdqRemoveNextIo FakeRemove
#define FltCbdqDisable(q) ((void)(q),Disabled=1)
#define ExInitializeRundownProtection(r) ((void)(r),Rundown=0)
#define ExAcquireRundownProtection(r) ((void)(r),RefTake())
#define ExReleaseRundownProtection(r) ((void)(r),--RemovesHeld)
#define ExWaitForRundownProtectionRelease(r) ((void)(r),RefEnd())
#define ExAllocateTimer FakeTimer
#define ExSetTimer FakeArm
#define ExDeleteTimer FakeDelete
#define FltAllocateGenericWorkItem FakeWorkItem
#define FltQueueGenericWorkItem FakePost
#define FltFreeGenericWorkItem FakeReleaseWork
#define FltCompletePendedPreOperation FakeComplete
#define FltIsIoCanceled WasCancelled
