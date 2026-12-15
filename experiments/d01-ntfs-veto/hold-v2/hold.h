/* One instance for the entire load. Only the CBDQ callbacks access Slot.
 * State and Closing use the same lock as CBDQ. No completion under this lock. */
enum Phase { Idle, Watching, InQueue, Eligible, HandedOff, Stopped };
static KSPIN_LOCK Gate;
static FLT_CALLBACK_DATA_QUEUE Queue;
static EX_RUNDOWN_REF Removes;
static PFLT_CALLBACK_DATA Slot;
static enum Phase State;
static BOOLEAN Closing;
static PEX_TIMER Limit;
static ULONGLONG Started;
static UCHAR OldContext, ControlContext;
#define TICKS_1S 10000000LL
#define WATCH_LENGTH (4096u + 4u * (Cookie & 0xfffu))
#define QUERY_LENGTH (24576u + 4u * (Cookie >> 12))
#define D01_CTL FSCTL_GET_NTFS_VOLUME_DATA

static VOID FLTAPI Acquire(PFLT_CALLBACK_DATA_QUEUE q, PKIRQL old)
{
    UNREFERENCED_PARAMETER(q);
    KeAcquireSpinLock(&Gate, old);
}
static VOID FLTAPI Release(PFLT_CALLBACK_DATA_QUEUE q, KIRQL old)
{
    UNREFERENCED_PARAMETER(q);
    KeReleaseSpinLock(&Gate, old);
}

static NTSTATUS FLTAPI Put(PFLT_CALLBACK_DATA_QUEUE q, PFLT_CALLBACK_DATA data, PVOID state)
{
    UNREFERENCED_PARAMETER(q);
    if (Closing || State != Watching || Slot || Lost) return STATUS_DEVICE_NOT_READY;
    Slot = data;
    State = InQueue;
    *(BOOLEAN *)state = TRUE;
    Started = KeQueryInterruptTime();
    (void)ExSetTimer(Limit, -TICKS_1S, 0, NULL);
    return STATUS_SUCCESS;
}
static VOID FLTAPI Take(PFLT_CALLBACK_DATA_QUEUE q, PFLT_CALLBACK_DATA data)
{
    UNREFERENCED_PARAMETER(q);
    NT_ASSERT(Slot == data);
    UNREFERENCED_PARAMETER(data);
    Slot = NULL;
}
static PFLT_CALLBACK_DATA FLTAPI Peek(PFLT_CALLBACK_DATA_QUEUE q,
                                       PFLT_CALLBACK_DATA previous, PVOID context)
{
    UNREFERENCED_PARAMETER(q);
    UNREFERENCED_PARAMETER(context);
    return previous ? NULL : Slot;
}

/* A posted worker holds a filter reference, not an I/O pointer. The timer
 * and work item may race teardown. Guard only the reference to the queue. */
static PFLT_CALLBACK_DATA Claim(void)
{
    if (!ExAcquireRundownProtection(&Removes)) return NULL;
    PFLT_CALLBACK_DATA data = FltCbdqRemoveNextIo(&Queue, NULL);
    ExReleaseRundownProtection(&Removes);
    return data;
}
static void RejectHeld(PFLT_CALLBACK_DATA data, NTSTATUS reason)
{
    KIRQL old;
    Acquire(&Queue, &old);
    State = Stopped;
    Release(&Queue, old);
    Record(Local, 0, D01_CTL, reason);
    data->IoStatus.Status = reason;
    data->IoStatus.Information = 0;
    FltCompletePendedPreOperation(data, FLT_PREOP_COMPLETE, NULL);
}
static VOID FLTAPI CancelHeld(PFLT_CALLBACK_DATA_QUEUE q, PFLT_CALLBACK_DATA data)
{
    UNREFERENCED_PARAMETER(q);
    /* The manager has already removed this entry. */
    RejectHeld(data, STATUS_CANCELLED);
}
static void Expire(PEX_TIMER timer, PVOID context)
{
    UNREFERENCED_PARAMETER(timer);
    UNREFERENCED_PARAMETER(context);
    PFLT_CALLBACK_DATA data = Claim();
    if (data) RejectHeld(data, STATUS_IO_TIMEOUT);
}
static BOOLEAN InitGate(PFLT_INSTANCE instance)
{
    KeInitializeSpinLock(&Gate);
    ExInitializeRundownProtection(&Removes);
    if (FltCbdqInitialize(instance, &Queue, Put, Take, Peek, Acquire, Release, CancelHeld)
        != STATUS_SUCCESS) return FALSE;
    Limit = ExAllocateTimer(Expire, NULL, 0);
    return Limit != NULL;
}
static void CloseGate(void)
{
    KIRQL old;
    Acquire(&Queue, &old);
    Closing = TRUE;
    Release(&Queue, old);
    FltCbdqDisable(&Queue);
    /* PASSIVE_LEVEL. An inserted packet is either removed here or has an
     * exclusive owner already. No wait spans completion or user activity. */
    (void)ExDeleteTimer(Limit, TRUE, TRUE, NULL);
    ExWaitForRundownProtectionRelease(&Removes);
    PFLT_CALLBACK_DATA data = FltCbdqRemoveNextIo(&Queue, NULL);
    if (data) RejectHeld(data, STATUS_DEVICE_NOT_READY);
}
static VOID FLTAPI Work(PFLT_GENERIC_WORKITEM work, PVOID filter, PVOID context)
{
    UNREFERENCED_PARAMETER(filter);
    UNREFERENCED_PARAMETER(context);
    PFLT_CALLBACK_DATA data = Claim();
    if (data) {
        KIRQL old;
        Record(Taken, 0, D01_CTL, STATUS_SUCCESS);
        BOOLEAN canceled = FltIsIoCanceled(data);
        NTSTATUS reason;
        Acquire(&Queue, &old);
        ULONGLONG age = KeQueryInterruptTime() - Started;
        if (Closing || State != Eligible || Lost) reason = STATUS_DEVICE_NOT_READY;
        else if (canceled) reason = STATUS_CANCELLED;
        else if (age >= TICKS_1S) reason = STATUS_IO_TIMEOUT;
        else {
            State = HandedOff;   /* this is the single decision point */
            reason = STATUS_SUCCESS;
        }
        Release(&Queue, old);
        if (reason != STATUS_SUCCESS) RejectHeld(data, reason);
        else {
            /* Capture the decision age (100 ns units), not a completion deadline. */
            Sized(Forward, 0, D01_CTL, STATUS_SUCCESS, (ULONG_PTR)age);
            if (Lost) RejectHeld(data, STATUS_UNSUCCESSFUL);
            else FltCompletePendedPreOperation(data, FLT_PREOP_SUCCESS_WITH_CALLBACK, &ControlContext);
        }
    }
    FltFreeGenericWorkItem(work);
}

static BOOLEAN EligibleCaller(PFLT_CALLBACK_DATA d)
{
    return FLT_IS_IRP_OPERATION(d) && !FlagOn(d->Iopb->IrpFlags, IRP_PAGING_IO)
        && d->RequestorMode == UserMode && FltGetRequestorProcessId(d) == OwnerPid;
}
static FLT_PREOP_CALLBACK_STATUS FLTAPI Notice(PFLT_CALLBACK_DATA data, PCFLT_RELATED_OBJECTS o, PVOID *context)
{
    UNREFERENCED_PARAMETER(o);
    *context = NULL;
    const FLT_IO_PARAMETER_BLOCK *i = data->Iopb;
    if (i->MinorFunction != IRP_MN_NOTIFY_CHANGE_DIRECTORY ||
        i->Parameters.DirectoryControl.NotifyDirectory.CompletionFilter != FILE_NOTIFY_CHANGE_FILE_NAME ||
        i->Parameters.DirectoryControl.NotifyDirectory.Length != WATCH_LENGTH || !EligibleCaller(data))
        return FLT_PREOP_SUCCESS_NO_CALLBACK;
    KIRQL old;
    Acquire(&Queue, &old);
    BOOLEAN first = !Closing && State == Idle;
    if (first) State = Watching;
    Release(&Queue, old);
    if (!first) {
        Record(Invalid, i->MinorFunction, WATCH_LENGTH, STATUS_DEVICE_BUSY);
        return FLT_PREOP_SUCCESS_NO_CALLBACK;
    }
    *context = &OldContext;
    Record(NoticeBegin, i->MinorFunction, WATCH_LENGTH, STATUS_SUCCESS);
    return FLT_PREOP_SUCCESS_WITH_CALLBACK;
}
static FLT_POSTOP_CALLBACK_STATUS FLTAPI Observe(PFLT_CALLBACK_DATA data, PCFLT_RELATED_OBJECTS o,
                                                PVOID context, FLT_POST_OPERATION_FLAGS flags)
{
    UNREFERENCED_PARAMETER(o);
    if (FlagOn(flags, FLTFL_POST_OPERATION_DRAINING)) {
        /* Never examine a teardown copy or treat it as actual completion. */
        Record(Invalid, 0, 0, STATUS_DEVICE_NOT_READY);
        return FLT_POSTOP_FINISHED_PROCESSING;
    }
    if (context == &ControlContext) {
        Sized(Reply, 0, D01_CTL, data->IoStatus.Status, data->IoStatus.Information);
        return FLT_POSTOP_FINISHED_PROCESSING;
    }
    KIRQL old;
    BOOLEAN ok = context == &OldContext && data->IoStatus.Status == STATUS_CANCELLED
        && data->IoStatus.Information == 0;
    Acquire(&Queue, &old);
    BOOLEAN eligible = ok && !Closing && !Lost && State == InQueue && Slot != NULL;
    if (State == Watching || State == InQueue) State = eligible ? Eligible : Stopped;
    Release(&Queue, old);
    /* Serialize terminal arrival with Put before any logging can yield. */
    Sized(NoticeDone, IRP_MN_NOTIFY_CHANGE_DIRECTORY, WATCH_LENGTH, data->IoStatus.Status, data->IoStatus.Information);
    NTSTATUS failure = STATUS_DEVICE_NOT_READY;
    if (eligible && !Lost) {
        PFLT_GENERIC_WORKITEM work = FltAllocateGenericWorkItem();
        if (work) {
            failure = FltQueueGenericWorkItem(work, Registered, Work, DelayedWorkQueue, NULL);
            if (failure == STATUS_SUCCESS) return FLT_POSTOP_FINISHED_PROCESSING;
            FltFreeGenericWorkItem(work);
        } else failure = STATUS_INSUFFICIENT_RESOURCES;
    }
    PFLT_CALLBACK_DATA blocked = Claim();
    if (blocked) RejectHeld(blocked, failure);
    return FLT_POSTOP_FINISHED_PROCESSING;
}

/* Exactly one insert, including synchronous cancellation inside InsertIo.
 * On acceptance the pre-callback may no longer even read the callback data. */
static FLT_PREOP_CALLBACK_STATUS Hold(PFLT_CALLBACK_DATA data)
{
    BOOLEAN accepted = FALSE;
    NTSTATUS status;
    if (!EligibleCaller(data) || FltIsIoCanceled(data)) status = STATUS_CANCELLED;
    else {
        Record(Offer, 0, D01_CTL, STATUS_SUCCESS);
        status = FltCbdqInsertIo(&Queue, data, NULL, &accepted);
        if (accepted || status == STATUS_SUCCESS) {
            Record(Queued, 0, D01_CTL, status);
            return FLT_PREOP_PENDING;
        }
    }
    if (NT_SUCCESS(status)) status = STATUS_UNSUCCESSFUL;
    data->IoStatus.Status = status;
    data->IoStatus.Information = 0;
    Record(Invalid, 0, D01_CTL, status);
    return FLT_PREOP_COMPLETE;
}
