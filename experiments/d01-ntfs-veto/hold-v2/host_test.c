/* Host tests on the same WDK types and callbacks as the unsigned image. */
#ifdef NDEBUG
#error assertions required
#endif
#include "host_ddi.h"
#include "D01Veto.c"
#include <stdlib.h>
#include <string.h>

static DRIVER_OBJECT Driver;
static UNICODE_STRING Registry;
static FLT_RELATED_OBJECTS Objects={.Instance=(PFLT_INSTANCE)2,.Volume=(PFLT_VOLUME)3};
static FLT_IO_PARAMETER_BLOCK Cmd, Watch;
static FLT_CALLBACK_DATA Query={.Iopb=&Cmd}, Old={.Iopb=&Watch};
static PVOID Returned, Tag;
static NTSTATUS Setup(void)
{
    return Registration.InstanceSetupCallback(&Objects,2,FILE_DEVICE_DISK_FILE_SYSTEM,FLT_FSTYPE_NTFS);
}
static void Boot(void)
{
    FakeDevice=L"\\Device\\HarddiskVolume8";
    FakeVolume=L"\\??\\Volume{dd776644-aaaa-bbbb-cccc-aaaabbbbcccc}";
    FakeParametersOk=1;
    assert(NT_SUCCESS(DriverEntry(&Driver,&Registry)) && Cookie==0x10203 && OwnerPid==49);
    assert(Registration.OperationRegistration[0].PreOperation==D01Pre);
    assert(Registration.OperationRegistration[1].PreOperation==Notice);
    assert(Registration.OperationRegistration[0].PostOperation==Observe);
    assert(Registration.OperationRegistration[1].PostOperation==Observe);
    assert(Registration.OperationRegistration[2].MajorFunction==IRP_MJ_OPERATION_END);
    assert(D01Setup(&Objects,1,FILE_DEVICE_DISK_FILE_SYSTEM,FLT_FSTYPE_NTFS)==STATUS_FLT_DO_NOT_ATTACH);
    FakeBoot=1;assert(Setup()==STATUS_FLT_DO_NOT_ATTACH);FakeBoot=0;
    assert(Setup()==STATUS_SUCCESS && Timers==1);
    assert(Setup()==STATUS_FLT_DO_NOT_ATTACH);
    Request=&Query;
    Old.RequestorMode=Query.RequestorMode=UserMode;
    Old.Flags=Query.Flags=FLTFL_CALLBACK_DATA_IRP_OPERATION;
    Watch.MajorFunction=IRP_MJ_DIRECTORY_CONTROL;
    Watch.MinorFunction=IRP_MN_NOTIFY_CHANGE_DIRECTORY;
    Watch.Parameters.DirectoryControl.NotifyDirectory.Length=WATCH_LENGTH;
    Watch.Parameters.DirectoryControl.NotifyDirectory.CompletionFilter=FILE_NOTIFY_CHANGE_FILE_NAME;
    Cmd.MajorFunction=IRP_MJ_FILE_SYSTEM_CONTROL;
    Cmd.Parameters.FileSystemControl.Common.OutputBufferLength=QUERY_LENGTH;
    Cmd.Parameters.FileSystemControl.Common.FsControlCode=D01_CTL;
}
static FLT_PREOP_CALLBACK_STATUS Submit(void) {
    Returned=(PVOID)1;
    FLT_PREOP_CALLBACK_STATUS s=FakePre(&Query,&Objects,&Returned);
    assert(!Returned);
    return s;
}
static FLT_PREOP_CALLBACK_STATUS RacingOffer;
static void InjectOffer(void){ RacingOffer=Submit(); }
static void OldStart(void)
{
    assert(Notice(&Old,&Objects,&Tag)==FLT_PREOP_SUCCESS_WITH_CALLBACK && Tag==&OldContext);
}
static void OldEnd(NTSTATUS status, ULONG_PTR bytes, FLT_POST_OPERATION_FLAGS flags) {
    Old.IoStatus.Status=status;Old.IoStatus.Information=bytes;
    assert(Observe(&Old,&Objects,Tag,flags)==FLT_POSTOP_FINISHED_PROCESSING);
}
static void NotifyInRace(void) {OldEnd(STATUS_CANCELLED,0,0);}
static void SignalClosing(void) {
    KIRQL k;Acquire(&Queue,&k); Closing=TRUE;Release(&Queue,k);
}
static void ExpireNow(void){assert(Armed);Time+=10000000;Expiry(Limit,NULL);}
static void Close(void){D01Teardown(&Objects,2);assert(!Timers && Disabled && Rundown && !Slot);}
static void FinishChecks(void){
    RunWorker();
    assert(!WorkOwned && !Slot && !RemovesHeld && !Locked && !Timers);
    assert(!D01Unload(0) && !FakeRegistered && !FakeProvider && FakeEndCount==1);
}
/* A cancellation decided after Take and a cancellation won inside CBDQ
 * can have the same status. Check the decisions leading to that result. */
static void CheckSequence(const ULONG *expected, size_t n, NTSTATUS local)
{
    if ((size_t)FakeEvents != n) {
        fprintf(stderr, "unexpected event count %d\n", FakeEvents);
        exit(4);
    }
    for (size_t i = 0; i < n; ++i) {
        D01Event e;
        memcpy(&e, FakeHistory[i], sizeof(e));
        ULONG status = e.Kind == NoticeDone ? (ULONG)STATUS_CANCELLED :
                       e.Kind == Local ? (ULONG)local : 0;
        if (e.Sequence != (LONG64)i + 1 || e.Kind != expected[i] ||
            e.Status != status || e.Cookie != Cookie || e.Lost || e.Reserved ||
            (e.Kind == Local && (e.Code != D01_CTL || e.Bytes || e.Minor))) {
            fprintf(stderr, "unexpected decision at event %zu\n", i + 1);
            exit(5);
        }
    }
    if (local != STATUS_SUCCESS && (FinalStatus != local || Sends || Completes != 1)) {
        fprintf(stderr, "incorrect owner or terminal status\n");
        exit(6);
    }
}
static void PassThrough(ULONG code)
{
    FLT_IO_PARAMETER_BLOCK io = {0};
    FLT_CALLBACK_DATA data = {.Iopb=&io, .Flags=FLTFL_CALLBACK_DATA_IRP_OPERATION,
                              .RequestorMode=UserMode};
    PVOID context = NULL;
    io.MajorFunction = IRP_MJ_FILE_SYSTEM_CONTROL;
    io.Parameters.FileSystemControl.Common.FsControlCode = code;
    io.Parameters.FileSystemControl.Common.OutputBufferLength = 96;
    assert(FakePre(&data, &Objects, &context) == FLT_PREOP_SUCCESS_NO_CALLBACK && !context);
}
static void ObservedWindow(int cancel_query)
{
    static const ULONG expected[] = {
        Start, Bind, Pass, Pass, Pass, NoticeBegin, Offer, Queued, NoticeDone,
        Taken, Forward, Reply, Pass, Pass, Pass, Pass, Pass, TearDown, End
    };
    static const ULONG cancelled[] = {
        Start, Bind, Pass, Pass, Pass, NoticeBegin, Offer, Queued, Local,
        NoticeDone, Pass, Pass, Pass, Pass, Pass, TearDown, End
    };
    PassThrough(FSCTL_CORRUPTION_HANDLING);
    PassThrough(FSCTL_CORRUPTION_HANDLING);
    PassThrough(D01_CTL);
    OldStart();
    assert(Submit() == FLT_PREOP_PENDING && !Completes && Slot == &Query);
    if (cancel_query) {
        FakeCancel(&Queue);
        assert(!Slot && !Sends && Completes == 1 && FinalStatus == STATUS_CANCELLED);
        NotifyInRace();
        assert(!WorkPosted && !Sends && Completes == 1);
    } else {
        NotifyInRace();
        assert(WorkPosted == 1 && !Completes && Slot == &Query);
        RunWorker();
        assert(Completes == 1 && Sends == 1 && !Slot && PostContext == &ControlContext);
        Query.IoStatus.Status = STATUS_SUCCESS;
        Query.IoStatus.Information = 128;
        assert(Observe(&Query,&Objects,PostContext,0) == FLT_POSTOP_FINISHED_PROCESSING);
    }
    for (int i = 0; i < 4; ++i) PassThrough(FSCTL_CORRUPTION_HANDLING);
    PassThrough(D01_CTL);
    Close();
    FinishChecks();
    if (cancel_query) {
        CheckSequence(cancelled, RTL_NUMBER_OF(cancelled), STATUS_CANCELLED);
    } else {
        CheckSequence(expected, RTL_NUMBER_OF(expected), STATUS_SUCCESS);
        assert(FakeHistory[11][8] == 128 && FakeHistory[10][8] == 0);
    }
}

/* Separate decisions: return to Filter Manager, terminal post, next attach.
 * No kernel timer, real dismount or lower file-system request runs here. */
static void TeardownWindow(int n)
{
    const ULONG dismount = FLTFL_INSTANCE_TEARDOWN_VOLUME_DISMOUNT;
    OldStart();
    assert(Submit() == FLT_PREOP_PENDING);
    NotifyInRace();
    assert(State == Eligible && Slot == &Query && WorkPosted == 1 && !Completes);
    if (n == 31) {
        RunWorker();
        assert(Completes == 1 && Sends == 1 && PostContext == &ControlContext);
        assert(State == HandedOff && FakeLast[2] == Forward);
    } else if (n == 32) {
        // Only the Forward event fails, after the worker selected HandedOff.
        FailEventKind = Forward;
        RunWorker();
        assert(Lost && State == Stopped && !Sends && Completes == 1);
        assert(FinalStatus == STATUS_UNSUCCESSFUL && FakeEvents == 8);
        assert(FakeHistory[6][2] == Taken && FakeHistory[6][0] == 7);
        assert(FakeLast[2] == Local && FakeLast[0] == 9 && FakeLast[6] == 1);
    }

    Registration.InstanceTeardownStartCallback(&Objects, dismount);
    assert(Closing && Disabled && Rundown && !Timers && !Slot && !FakeDenied);
    assert(FakeLast[2] == TearDown && FakeLast[4] == dismount);
    RunWorker(); // case 30 still had a posted worker when teardown started
    assert(Completes == 1 && !WorkOwned && !RemovesHeld);
    if (n == 30) {
        assert(!Sends && FinalStatus == STATUS_DEVICE_NOT_READY);
        assert(FakeEvents == 8 && FakeHistory[6][2] == Local);
    } else if (n == 31) {
        // A draining copy that looks successful cannot prove a lower reply.
        FLT_CALLBACK_DATA copy = Query;
        copy.IoStatus.Status = STATUS_SUCCESS;
        copy.IoStatus.Information = 128;
        assert(Registration.OperationRegistration[0].PostOperation(
            &copy, &Objects, PostContext, FLTFL_POST_OPERATION_DRAINING) ==
            FLT_POSTOP_FINISHED_PROCESSING);
        assert(Sends == 1 && Completes == 1 && FakeEvents == 10);
        assert(FakeLast[2] == Invalid && FakeLast[5] == (ULONG)STATUS_DEVICE_NOT_READY);
        assert(!FakeLast[8]);
    }
    for (int i = 0; i < FakeEvents; ++i) assert(FakeHistory[i][2] != Reply);

    // The shim still offers the original names on a fresh volume object.
    FLT_RELATED_OBJECTS next = {.Instance = (PFLT_INSTANCE)4, .Volume = (PFLT_VOLUME)5};
    int before = FakeLookups;
    const ULONG automatic = FLTFL_INSTANCE_SETUP_AUTOMATIC_ATTACHMENT |
                            FLTFL_INSTANCE_SETUP_NEWLY_MOUNTED_VOLUME;
    assert(Registration.InstanceSetupCallback(&next, automatic,
        FILE_DEVICE_DISK_FILE_SYSTEM, FLT_FSTYPE_NTFS) == STATUS_FLT_DO_NOT_ATTACH);
    assert(Registration.InstanceSetupCallback(&next, FLTFL_INSTANCE_SETUP_MANUAL_ATTACHMENT,
        FILE_DEVICE_DISK_FILE_SYSTEM, FLT_FSTYPE_NTFS) == STATUS_FLT_DO_NOT_ATTACH);
    assert(FakeLookups == before && !Timers && Completes == 1);
    FinishChecks();
    assert(FakeEndLost == (n == 32));
}

static void Run(int n) {
    if(n==23){
        FakeParametersOk=1;FakeVolume=L"test";FakeDevice=L"abc";FakeOwner=L"00000030000000";
        assert(!NT_SUCCESS(DriverEntry(&Driver,&Registry)) && !FakeProvider);return;
    }
    Boot();
    if (n >= 30) { TeardownWindow(n); return; }
    if(n==28 || n==29){ObservedWindow(n==29);return;}
    if(n==0){
        Cmd.Parameters.FileSystemControl.Common.FsControlCode=FSCTL_LOCK_VOLUME;
        assert(Submit()==FLT_PREOP_COMPLETE && Query.IoStatus.Status==STATUS_ACCESS_DENIED);
        Cmd.Parameters.FileSystemControl.Common.FsControlCode=FSCTL_DISMOUNT_VOLUME;
        assert(Submit()==FLT_PREOP_COMPLETE && Query.IoStatus.Status==STATUS_ACCESS_DENIED);
        assert(FakeDenied==2);
        Cmd.Parameters.FileSystemControl.Common.FsControlCode=D01_CTL;
        Pid=50;assert(Notice(&Old,&Objects,&Tag)==FLT_PREOP_SUCCESS_NO_CALLBACK && !Tag);
        assert(Submit()==FLT_PREOP_SUCCESS_NO_CALLBACK);Pid=49;
        Watch.Parameters.DirectoryControl.NotifyDirectory.Length++;
        assert(Notice(&Old,&Objects,&Tag)==FLT_PREOP_SUCCESS_NO_CALLBACK && !Tag);
        Cmd.Parameters.FileSystemControl.Common.OutputBufferLength--;
        assert(Submit()==FLT_PREOP_SUCCESS_NO_CALLBACK);
        Cmd.Parameters.FileSystemControl.Common.OutputBufferLength++;
        Cmd.IrpFlags=IRP_PAGING_IO;assert(Submit()==FLT_PREOP_SUCCESS_NO_CALLBACK);
        Cmd.IrpFlags=0;Query.Flags=FLTFL_CALLBACK_DATA_FAST_IO_OPERATION;
        assert(Submit()==FLT_PREOP_SUCCESS_NO_CALLBACK);
        assert(State==Idle && !Completes && !Sends); Close();FinishChecks();return;
    }
    if(n==1){
        assert(Submit()==FLT_PREOP_COMPLETE && !NT_SUCCESS(Query.IoStatus.Status));Close();FinishChecks();return;
    }
    OldStart();
    if(n==27){
        OfferInNotice=1;NotifyInRace();
        if(RacingOffer!=FLT_PREOP_COMPLETE || Slot || Armed || WorkPosted || Sends) {
            puts("EARLY_NOTICE_ACKNOWLEDGED: insertion happened during earlier notification");
            exit(7);
        }
        Close();FinishChecks();return;
    }
    if(n==2)InsertError=1;
    if(n==3)Cancelled=1;
    if(n==4)NoticeDuringInsert=1;
    if(n==5)NotifyInRace();
    if(n>=2 && n<=5){
        assert(Submit()==FLT_PREOP_COMPLETE && !NT_SUCCESS(Query.IoStatus.Status));
        assert(!Slot && !Armed && !Completes && !Sends);
        if(n<4)OldEnd(0,0,FLTFL_POST_OPERATION_DRAINING);
        Close();FinishChecks();return;
    }
    if(n==6)InlineCancel=1;
    if(n==7){NoticeDuringInsert=2;WorkEarly=1;}
    assert(Submit()==FLT_PREOP_PENDING && Armed);
    if(n!=6 && n!=7) assert(!Completes && !Sends && Slot==&Query && State==InQueue);
    int torn=0;
    switch(n) {
    case 6: NotifyInRace();break;
    case 7: break;
    case 8: FakeCancel(&Queue);NotifyInRace();break;
    case 9: ExpireNow();NotifyInRace();break;
    case 10: Close();torn=1;OldEnd(0,0,FLTFL_POST_OPERATION_DRAINING);break;
    case 11: OldEnd(STATUS_SUCCESS,0,0);break;
    case 12: OldEnd(STATUS_CANCELLED,2,0);break;
    case 13: OldEnd(STATUS_CANCELLED,0,FLTFL_POST_OPERATION_DRAINING);ExpireNow();break;
    case 14: WErr=1;NotifyInRace();break;
    case 15: AllocFails=1;NotifyInRace();break;
    case 16: NotifyInRace();FakeCancel(&Queue);break;
    case 17: NotifyInRace();ExpireNow();break;
    case 18: NotifyInRace();TimerInside=1;Close();torn=1;break;
    case 19: NotifyInRace();FaultAfterClaim=1;break;
    case 20: NotifyInRace();FaultAfterClaim=2;break;
    case 21: NotifyInRace();FaultAfterClaim=3;break;
    case 22: NotifyInRace();FakeLogFails=1;break;
    case 24: NotifyInRace();break;
    case 25: Time=10000001;NotifyInRace();break;
    case 26: NotifyInRace();Close();torn=1;break;
    default: assert(0);
    }
    RunWorker();FakeLogFails=0;
    assert(Completes==1 && !Slot && WorkPosted<=1);
    if(n==8 || n==9) {
        static const ULONG early[] = {Start,Bind,NoticeBegin,Offer,Queued,Local,NoticeDone};
        CheckSequence(early, RTL_NUMBER_OF(early), n==8 ? STATUS_CANCELLED : STATUS_IO_TIMEOUT);
    } else if(n==16) {
        static const ULONG racing[] = {Start,Bind,NoticeBegin,Offer,Queued,NoticeDone,Local};
        CheckSequence(racing, RTL_NUMBER_OF(racing), STATUS_CANCELLED);
    } else if(n==19 || n==20) {
        static const ULONG owned[] = {Start,Bind,NoticeBegin,Offer,Queued,NoticeDone,Taken,Local};
        CheckSequence(owned, RTL_NUMBER_OF(owned), n==19 ? STATUS_CANCELLED : STATUS_IO_TIMEOUT);
    }
    if(n==7 || n==24){
        assert(Sends==1 && State==HandedOff && PostContext==&ControlContext);
        Query.IoStatus.Status=STATUS_SUCCESS;Query.IoStatus.Information=96;
        assert(Observe(&Query,&Objects,PostContext,0)==FLT_POSTOP_FINISHED_PROCESSING);
        assert(FakeLast[2]==Reply && FakeLast[7]==Cookie && FakeLast[8]==96);
        ExpireNow();
        assert(Submit()==FLT_PREOP_COMPLETE);
    } else assert(!Sends && !NT_SUCCESS(FinalStatus));
    if(!torn)Close();
    assert(Completes==1); FinishChecks();
}
int main(int argc,char **argv) {
    if(argc!=2 || !argv[1][0] || strspn(argv[1],"0123456789")!=strlen(argv[1])) return 2;
    long value = strtol(argv[1],NULL,10);
    if(value<0 || value>32) return 2;
    int n=(int)value;
    Run(n);printf("ok %d\n",n);return 0;
}
