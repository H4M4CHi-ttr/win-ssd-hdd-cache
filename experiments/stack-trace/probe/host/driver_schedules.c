/* Literal schedules exercise the ACTUAL driver TU. The only substitutions are
 * the isolated host DDI provider and host threading/guard-page platform. */
#include <ntddk.h>
#include <stdio.h>
#include <string.h>
#include "../wdk/driver.c"

static FILE_OBJECT file_a, file_b;
static int open_a, open_b;
static unsigned passed;
typedef struct { PIRP irp; UCHAR *bytes; NTSTATUS returned; HResult result; } CommandResult;
typedef struct { PDEVICE_OBJECT device; PIRP irp; unsigned label; NTSTATUS result; int add; } Job;

static void expect(int value) { h_expect(value, "literal_schedule_expectation"); }
static void put32(UCHAR *bytes, ULONG value)
{ unsigned i; for (i = 0; i < 4; ++i) bytes[i] = (UCHAR)(value >> (8u * i)); }
static void put64(UCHAR *bytes, ULONGLONG value)
{ unsigned i; for (i = 0; i < 8; ++i) bytes[i] = (UCHAR)(value >> (8u * i)); }
static ULONG get32(const UCHAR *bytes)
{ ULONG result = 0; unsigned i; for (i = 0; i < 4; ++i) result |= (ULONG)bytes[i] << (8u * i); return result; }
static ULONGLONG get64(const UCHAR *bytes)
{ ULONGLONG result = 0; unsigned i; for (i = 0; i < 8; ++i) result |= (ULONGLONG)bytes[i] << (8u * i); return result; }
static P04FilterExtension *extension(void) { return h_fdo()->DeviceExtension; }
static WinCacheP04Stats stats(void)
{
    WinCacheP04Stats result; KIRQL old; P04FilterExtension *value = extension();
    KeAcquireSpinLock(&value->StateLock, &old);
    win_cache_p04_stats(&value->Recorder, &result);
    KeReleaseSpinLock(&value->StateLock, old); return result;
}
static PIRP request(UCHAR major, UCHAR minor)
{
    PIRP result = h_request(major, minor);
    if (major == IRP_MJ_READ || major == IRP_MJ_WRITE) {
        result->Stack[0].Parameters.Read.ByteOffset.QuadPart = 4096;
        result->Stack[0].Parameters.Read.Length = 512;
    }
    return result;
}
static HLowerPlan delayed(NTSTATUS result)
{ HLowerPlan plan = {1, STATUS_PENDING, result, 512, TRUE, FALSE, DISPATCH_LEVEL}; return plan; }
static void job_dispatch(void *context)
{
    Job *job = context; h_thread_label(job->label);
    if (job->add) job->result = h_driver()->DriverExtension->AddDevice(h_driver(), h_pdo());
    else job->result = h_dispatch(job->device, job->irp);
}
static void job_complete(void *context)
{ Job *job = context; h_thread_label(job->label); h_complete_lower(job->irp); }
static void start_fixture(void)
{
    UNICODE_STRING registry;
    h_reset(); memset(&file_a, 0, sizeof(file_a)); memset(&file_b, 0, sizeof(file_b)); open_a = open_b = 0;
    RtlInitUnicodeString(&registry, L"\\Registry\\Machine\\System\\CurrentControlSet\\Services\\P04Fixture");
    expect(DriverEntry(h_driver(), &registry) == STATUS_SUCCESS);
    expect(h_driver()->DriverExtension->AddDevice != NULL && h_driver()->DriverUnload != NULL);
}
static NTSTATUS file_irp(PFILE_OBJECT file, UCHAR major)
{
    PIRP value = request(major, 0); value->Stack[0].FileObject = file;
    return h_dispatch(h_cdo(), value);
}
static void create_a(void) { expect(file_irp(&file_a, IRP_MJ_CREATE) == STATUS_SUCCESS); open_a = 1; }
static void create_b(void) { expect(file_irp(&file_b, IRP_MJ_CREATE) == STATUS_SUCCESS); open_b = 1; }
static void close_a(void)
{
    expect(file_irp(&file_a, IRP_MJ_CLEANUP) == STATUS_SUCCESS);
    expect(file_irp(&file_a, IRP_MJ_CLOSE) == STATUS_SUCCESS); open_a = 0;
}
static void close_b(void)
{
    expect(file_irp(&file_b, IRP_MJ_CLEANUP) == STATUS_SUCCESS);
    expect(file_irp(&file_b, IRP_MJ_CLOSE) == STATUS_SUCCESS); open_b = 0;
}
static PIRP prepare_command(PFILE_OBJECT file, ULONG code, ULONGLONG session, ULONGLONG call,
                             ULONG maximum, ULONG input_length, ULONG output_length, UCHAR **buffer)
{
    PIRP value = request(IRP_MJ_DEVICE_CONTROL, 0);
    UCHAR *bytes = h_buffer(output_length > 48 ? output_length : 48);
    memset(bytes, 0xa5, output_length > 48 ? output_length : 48);
    memcpy(bytes, "WCHP04RQ", 8); put32(bytes + 8, 1); put32(bytes + 12, 48);
    put64(bytes + 16, session); put64(bytes + 24, 1); put64(bytes + 32, call);
    put32(bytes + 40, maximum); put32(bytes + 44, 0);
    value->AssociatedIrp.SystemBuffer = bytes; value->Stack[0].FileObject = file;
    value->Stack[0].Parameters.DeviceIoControl.IoControlCode = code;
    value->Stack[0].Parameters.DeviceIoControl.InputBufferLength = input_length;
    value->Stack[0].Parameters.DeviceIoControl.OutputBufferLength = output_length;
    *buffer = bytes; return value;
}
static CommandResult command_for(PFILE_OBJECT file, ULONG code, ULONGLONG call)
{
    CommandResult result; const ULONG capacity = code == 0x8337e008u ? 1680u : 144u;
    result.irp = prepare_command(file, code, 7, call, code == 0x8337e008u ? 16u : 0u, 48, capacity, &result.bytes);
    result.returned = h_dispatch(h_cdo(), result.irp); result.result = h_result(result.irp); return result;
}
static CommandResult command(ULONG code, ULONGLONG call) { return command_for(&file_a, code, call); }
static void attach(void)
{
    expect(h_driver()->DriverExtension->AddDevice(h_driver(), h_pdo()) == STATUS_SUCCESS);
    expect(h_fdo() != NULL && h_cdo() != NULL && g_P04.Target == h_fdo());
}
static void start(void)
{
    PIRP value = request(IRP_MJ_PNP, IRP_MN_START_DEVICE);
    expect(h_dispatch(h_fdo(), value) == STATUS_SUCCESS);
    expect(extension()->PnpState == 1 && h_result(value).completed == 1 && h_result(value).marked == 0);
}
static void running_fixture(void)
{
    CommandResult result; start_fixture(); attach(); start(); create_a(); result = command(0x8337e000u, 1);
    expect(result.returned == STATUS_SUCCESS && result.result.information == 144);
    expect(get32(result.bytes + 56) == 1 && get32(result.bytes + 60) == 1);
    expect(get32(result.bytes + 72) == 7 && get32(result.bytes + 76) == 0 && get64(result.bytes + 80) == 0);
}
static void finish_fixture(void)
{
    expect(h_pending_requests() == 0);
    if (h_fdo() != NULL && !h_device_freed(h_fdo())) {
        PIRP value = request(IRP_MJ_PNP, IRP_MN_REMOVE_DEVICE);
        expect(h_dispatch(h_fdo(), value) == STATUS_SUCCESS);
    }
    if (open_a) close_a();
    if (open_b) close_b();
    expect(h_live_devices() == 0 && h_open_handles() == 0 && h_pending_requests() == 0);
    expect(h_driver()->DeviceObject == NULL);
    h_driver()->DriverUnload(h_driver());
}
static void pass(const char *name) { ++passed; printf("P04_CASE_PASS %s\n", name); fflush(stdout); }

static void add_absent_no_attach(void)
{
    UNICODE_STRING registry;
    start_fixture(); h_set_selector(NULL, 0, REG_SZ, STATUS_OBJECT_NAME_NOT_FOUND);
    RtlInitUnicodeString(&registry, L"\\Registry\\Machine\\P04");
    expect(DriverEntry(h_driver(), &registry) == STATUS_SUCCESS);
    expect(P04AddDevice(h_driver(), h_pdo()) == STATUS_SUCCESS && h_live_devices() == 0);
    expect(h_count_operation(H_CREATE_FDO, NULL) == 0); finish_fixture();
}
static void add_malformed_no_attach(void)
{
    static const WCHAR values[][4] = {{'A',0,'B',0},{'A','B','C','D'},{0,0,0,0}};
    unsigned i;
    for (i = 0; i < 3; ++i) {
        UNICODE_STRING registry; start_fixture(); h_set_selector(values[i], 8, REG_SZ, STATUS_SUCCESS);
        RtlInitUnicodeString(&registry, L"\\Registry\\Machine\\P04");
        expect(DriverEntry(h_driver(), &registry) == STATUS_SUCCESS);
        expect(P04AddDevice(h_driver(), h_pdo()) == STATUS_SUCCESS && h_live_devices() == 0); finish_fixture();
    }
}
static void add_mismatch_no_attach(void)
{
    static const WCHAR wrong[] = L"PCI\\P04\\OTHER";
    start_fixture(); h_set_property(wrong, (ULONG)sizeof(wrong), DEVPROP_TYPE_STRING, STATUS_SUCCESS);
    expect(P04AddDevice(h_driver(), h_pdo()) == STATUS_SUCCESS && h_live_devices() == 0); finish_fixture();
}
static void add_exact_once(void)
{
    static const HOperation expected[] = {H_CREATE_FDO,H_INITIALIZE_FDO,H_CREATE_CDO,H_CREATE_LINK,H_ATTACH_OK};
    start_fixture(); attach(); expect(P04AddDevice(h_driver(), h_pdo()) == STATUS_SUCCESS);
    h_expect_setup(expected, sizeof(expected)/sizeof(expected[0]));
    expect(h_count_operation(H_ATTACH_OK, NULL) == 1 && g_P04.Binding == P04_ATTACHED);
    expect((h_fdo()->Flags & (DO_POWER_PAGABLE | DO_POWER_INRUSH | DO_DEVICE_INITIALIZING)) == 0);
    expect((h_fdo()->Flags & DO_DIRECT_IO) != 0 && stats().observer_state == 0); finish_fixture();
}
static void add_concurrent_exact_single_claim(void)
{
    Job first = {0}; P04HostThread *thread;
    start_fixture(); first.label = 1; first.add = 1;
    h_gate_arm(H_SPIN_RELEASE, &g_P04.PublicationLock, 1);
    thread = p04_host_thread_start(job_dispatch, &first); h_gate_wait();
    expect(g_P04.Binding == P04_PREPARING);
    expect(P04AddDevice(h_driver(), h_pdo()) == STATUS_SUCCESS && h_count_operation(H_ATTACH_OK, NULL) == 0);
    h_gate_release(); p04_host_thread_join(thread);
    expect(first.result == STATUS_SUCCESS && h_count_operation(H_ATTACH_OK, NULL) == 1); finish_fixture();
}
static void setup_failure(HOperation operation, const HOperation *expected, size_t count)
{
    start_fixture(); h_fail_next(operation);
    expect(P04AddDevice(h_driver(), h_pdo()) == STATUS_SUCCESS);
    h_expect_setup(expected, count);
    expect(g_P04.Target == NULL && g_P04.Binding == P04_UNBOUND && h_live_devices() == 0);
    expect(h_count_operation(H_DETACH, NULL) == 0 && h_count_operation(H_ANDWAIT_ENTER, NULL) == 0);
    finish_fixture();
}
static void add_create_fdo_failure(void)
{ const HOperation e[] = {H_CREATE_FDO}; setup_failure(H_CREATE_FDO,e,sizeof(e)/sizeof(e[0])); }
static void add_create_cdo_failure(void)
{ const HOperation e[] = {H_CREATE_FDO,H_INITIALIZE_FDO,H_CREATE_CDO,H_DELETE_FDO}; setup_failure(H_CREATE_CDO,e,sizeof(e)/sizeof(e[0])); }
static void add_link_failure(void)
{ const HOperation e[] = {H_CREATE_FDO,H_INITIALIZE_FDO,H_CREATE_CDO,H_CREATE_LINK,H_DELETE_CDO,H_DELETE_FDO}; setup_failure(H_CREATE_LINK,e,sizeof(e)/sizeof(e[0])); }
static void add_attach_failure(void)
{ const HOperation e[] = {H_CREATE_FDO,H_INITIALIZE_FDO,H_CREATE_CDO,H_CREATE_LINK,H_ATTACH_FAIL,H_DELETE_LINK,H_DELETE_CDO,H_DELETE_FDO}; setup_failure(H_ATTACH_FAIL,e,sizeof(e)/sizeof(e[0])); }
static void add_inline_dispatch_before_return(void)
{
    start_fixture(); h_inject_attach_dispatch(1); h_inject_early_create(1); attach();
    expect(stats().attempted == 0 && stats().active_contexts == 0 && h_remove_holds(&extension()->RemoveLock) == 0);
    expect(h_pending_requests() == 0 && h_open_handles() == 0); finish_fixture();
}
static void io_inline_success(void)
{
    PIRP value; WinCacheP04Stats s; CommandResult drain;
    running_fixture(); value = request(IRP_MJ_READ,0);
    expect(h_dispatch(h_fdo(),value) == STATUS_SUCCESS); s = stats();
    expect(s.attempted == 2 && s.dropped == 0 && s.active_contexts == 0 && s.queued_records == 2);
    expect(h_remove_holds(&extension()->RemoveLock) == 0 && h_result(value).completed == 1);
    drain = command(0x8337e008u,2);
    expect(drain.returned == STATUS_SUCCESS && drain.result.information == 336);
    expect(get64(drain.bytes+144) == 0 && get64(drain.bytes+152) == 1 && get32(drain.bytes+160) == 1);
    expect(get64(drain.bytes+240) == 1 && get64(drain.bytes+248) == 1 && get32(drain.bytes+256) == 2);
    expect(get32(drain.bytes+308) == 1 && get64(drain.bytes+312) == 512);
    expect(get64(drain.bytes+96) == 2 && get32(drain.bytes+68) == 0 && drain.bytes[336] == 0xa5);
    finish_fixture();
}
static void io_inline_complete_pending_return(void)
{
    PIRP value; HLowerPlan plan = {0,STATUS_PENDING,STATUS_SUCCESS,512,TRUE,FALSE,DISPATCH_LEVEL};
    running_fixture(); value = request(IRP_MJ_READ,0); h_plan(value,plan);
    expect(h_dispatch(h_fdo(),value) == STATUS_PENDING);
    expect(h_result(value).marked == 1 && h_result(value).completed == 1 && stats().active_contexts == 0);
    finish_fixture();
}
static void io_inline_return_after_target_freed(void)
{
    PIRP value, remove; Job dispatching={0}; P04HostThread *thread; PDEVICE_OBJECT target;
    running_fixture(); target=h_fdo(); value=request(IRP_MJ_READ,0);
    dispatching.device=target; dispatching.irp=value; dispatching.label=1;
    h_gate_arm(H_CALL_RETURN_BEFORE,value,1);
    thread=p04_host_thread_start(job_dispatch,&dispatching); h_gate_wait();
    expect(h_result(value).completed==1 && stats().active_contexts==0);
    remove=request(IRP_MJ_PNP,IRP_MN_REMOVE_DEVICE);
    expect(h_dispatch(target,remove)==STATUS_SUCCESS && h_device_freed(target));
    /* Both the completed IRP and the FDO/extension are inaccessible pages
     * before the ordinary dispatch resumes its post-IoCallDriver tail. */
    h_gate_release(); p04_host_thread_join(thread);
    expect(dispatching.result==STATUS_SUCCESS && h_result(value).completed==1);
    finish_fixture();
}
static void io_delayed_completion(void)
{
    PIRP value; running_fixture(); value=request(IRP_MJ_WRITE,0); h_plan(value,delayed(STATUS_SUCCESS));
    expect(h_dispatch(h_fdo(),value) == STATUS_PENDING);
    expect(stats().active_contexts == 1 && h_remove_holds(&extension()->RemoveLock) == 1);
    h_complete_lower(value);
    expect(stats().active_contexts == 0 && stats().attempted == 2 && h_result(value).marked == 1);
    finish_fixture();
}
static void io_cancel_and_error(void)
{
    unsigned i; const NTSTATUS outcomes[] = {STATUS_CANCELLED,STATUS_UNSUCCESSFUL};
    for(i=0;i<2;++i) {
        PIRP value; HLowerPlan plan={0,STATUS_UNSUCCESSFUL,STATUS_UNSUCCESSFUL,0xfedcba9876543210ULL,FALSE,FALSE,DISPATCH_LEVEL};
        CommandResult drain;
        running_fixture(); plan.returned=outcomes[i]; plan.completed=outcomes[i]; plan.cancel=(BOOLEAN)(i==0);
        value=request(IRP_MJ_READ,0); h_plan(value,plan); expect(h_dispatch(h_fdo(),value)==outcomes[i]);
        drain=command(0x8337e008u,2);
        expect(get32(drain.bytes+304)==(ULONG)outcomes[i] && get32(drain.bytes+308)==0 && get64(drain.bytes+312)==0);
        expect(h_result(value).information==0xfedcba9876543210ULL && stats().active_contexts==0); finish_fixture();
    }
}
static void observer_no_context_release_only(void)
{
    PIRP values[65]; unsigned i; WinCacheP04Stats s;
    running_fixture();
    for(i=0;i<65;++i) { values[i]=request(IRP_MJ_READ,0); h_plan(values[i],delayed(STATUS_SUCCESS)); expect(h_dispatch(h_fdo(),values[i])==STATUS_PENDING); }
    s=stats(); expect(s.attempted==65 && s.dropped==1 && s.active_contexts==64 && s.queued_records==64);
    expect(h_remove_holds(&extension()->RemoveLock)==65);
    for(i=0;i<65;++i) h_complete_lower(values[i]);
    expect(stats().attempted==129 && stats().active_contexts==0 && h_remove_holds(&extension()->RemoveLock)==0); finish_fixture();
}
static void observer_stopped_release_only(void)
{
    PIRP value; running_fixture(); expect(command(0x8337e00cu,2).returned==STATUS_SUCCESS);
    value=request(IRP_MJ_READ,0); h_plan(value,delayed(STATUS_SUCCESS)); expect(h_dispatch(h_fdo(),value)==STATUS_PENDING);
    expect(stats().active_contexts==0 && stats().attempted==0 && h_remove_holds(&extension()->RemoveLock)==1);
    h_complete_lower(value); expect(stats().attempted==0 && h_remove_holds(&extension()->RemoveLock)==0); finish_fixture();
}
/* BEGIN and ordinary dispatch must agree on the same side of the cut.
 * Keep the old interleaving: pause after releasing StateLock, before forwarding. */
static void boundary_marker(ULONG offset)
{
    HLowerPlan plan = {0, STATUS_SUCCESS, STATUS_SUCCESS, 4096, FALSE, FALSE, DISPATCH_LEVEL};
    PIRP marker = request(IRP_MJ_READ, 0);
    marker->Stack[0].Parameters.Read.ByteOffset.QuadPart = offset;
    marker->Stack[0].Parameters.Read.Length = 4096;
    h_plan(marker, plan);
    expect(h_dispatch(h_fdo(), marker) == STATUS_SUCCESS);
    expect(h_result(marker).completed == 1 && h_result(marker).information == 4096);
}

/* A dispatch can hold removal protection before the final marker and
 * still lose the recorder lock to STOP. Sealed is not a storage barrier. */
static void stop_selection_boundary(void)
{
    enum { NONE, LATE, INSIDE };
    UCHAR reference[1152] = {0};
    for (int mode = NONE; mode <= INSIDE; ++mode) {
        Job writer = {0};
        P04HostThread *thread = NULL;
        start_fixture(); attach(); start(); create_a();
        CommandResult begin = command(0x8337e000u, 1);
        expect(begin.returned == STATUS_SUCCESS && begin.result.information == 144);
        boundary_marker(56u << 20);
        PIRP tail = request(IRP_MJ_READ, 0);
        h_plan(tail, delayed(STATUS_SUCCESS));
        expect(h_dispatch(h_fdo(), tail) == STATUS_PENDING);
        if (mode != NONE) {
            writer.device = h_fdo(); writer.label = 1;
            writer.irp = request(IRP_MJ_WRITE, 0);
            writer.irp->Stack[0].Parameters.Write.ByteOffset.QuadPart = 1u << 20;
            writer.irp->Stack[0].Parameters.Write.Length = 4096;
            HLowerPlan plan = delayed(STATUS_SUCCESS);
            plan.information = 4096;
            h_plan(writer.irp, plan);
            h_gate_arm(H_SPIN_ACQUIRE_BEFORE, &extension()->StateLock, 1);
            thread = p04_host_thread_start(job_dispatch, &writer);
            h_gate_wait();
            expect(h_remove_holds(&extension()->RemoveLock) == 2);
            expect(!h_count_operation(H_FORWARD, writer.irp));
            if (mode == INSIDE) {
                h_gate_release(); p04_host_thread_join(thread);
                h_complete_lower(writer.irp);
            }
        }
        boundary_marker(60u << 20);
        CommandResult first = command(0x8337e008u, 2);
        expect(first.returned == STATUS_SUCCESS);
        expect(first.result.information == (mode == INSIDE ? 816u : 624u));
        CommandResult stop = command(0x8337e00cu, 3);
        expect(stop.returned == STATUS_SUCCESS && stop.result.information == 144);
        expect(stats().observer_state == WIN_CACHE_P04_STOPPING && stats().active_contexts == 1);
        if (mode == LATE) {
            h_gate_release(); p04_host_thread_join(thread);
            expect(h_remove_holds(&extension()->RemoveLock) == 2 && stats().active_contexts == 1);
            h_complete_lower(writer.irp);
            expect(stats().observer_state == WIN_CACHE_P04_STOPPING);
        }
        if (mode != NONE) {
            expect(writer.result == STATUS_PENDING && h_count_operation(H_FORWARD, writer.irp) == 1);
            HResult result = h_result(writer.irp);
            expect(result.completed == 1 && result.status == STATUS_SUCCESS && result.information == 4096);
        }
        h_complete_lower(tail);
        CommandResult last = command(0x8337e008u, 4);
        expect(last.returned == STATUS_SUCCESS && last.result.information == 240);
        WinCacheP04Stats s = stats();
        expect(s.observer_state == WIN_CACHE_P04_SEALED && !s.skipped && !s.dropped && !s.fault_mask);
        expect(!s.active_contexts && !s.queued_records && !h_remove_holds(&extension()->RemoveLock));
        if (mode == INSIDE) {
            expect(s.attempted == 8 && get32(first.bytes + 144 + 3 * 96 + 24) == IRP_MJ_WRITE);
        } else {
            UCHAR all[sizeof(reference)];
            expect(s.attempted == 6);
            memcpy(all, begin.bytes, 144);
            memcpy(all + 144, first.bytes, 624);
            memcpy(all + 768, stop.bytes, 144);
            memcpy(all + 912, last.bytes, 240);
            if (mode == NONE) memcpy(reference, all, sizeof(all));
            else expect(!memcmp(reference, all, sizeof(all)));
        }
        finish_fixture();
    }
}

static void expect_begin_blocked(void)
{
    CommandResult b = command(0x8337e000u, 1);
    WinCacheP04Stats s = stats();
    h_expect(b.returned == STATUS_DEVICE_NOT_READY, "begin_accepted_before_prior_completion");
    expect(b.result.completed == 1 && b.result.information == 0);
    expect(s.observer_state == WIN_CACHE_P04_UNARMED && s.session_id == 0);
    expect(!s.active_contexts && !s.attempted && !s.queued_records);
    expect(!extension()->LastCallId && !((P04ControlExtension *)h_cdo()->DeviceExtension)->Owner);
}

/* A CREATE on the observed FDO is not a collector open on the CDO.
 * Keep object identity in this host fixture only. The fake lower path
 * compares the entire forwarded stack with the original before completion. */
static void target_file_operation(PFILE_OBJECT file, UCHAR major)
{
    PIRP value = request(major, 0);
    HLowerPlan plan = {0, STATUS_SUCCESS, STATUS_SUCCESS, 0, FALSE, FALSE, PASSIVE_LEVEL};
    value->Stack[0].FileObject = file;
    if (major == IRP_MJ_CREATE) plan.information = 1;
    h_plan(value, plan);
    expect(h_dispatch(h_fdo(), value) == plan.returned);
    HResult r = h_result(value);
    expect(r.forwarded == 1 && r.completed == 1 && r.status == plan.completed);
}

/* Test-side association only. A number is scoped to one fixture and
 * reserved before CREATE is forwarded. No address enters a P04 record.
 * The harness supplies a continuous prefix and ordered lifetimes. */
typedef struct {
    PFILE_OBJECT file;
    ULONG birth;
} OpenInstance;
typedef struct {
    OpenInstance current[2];
    ULONG last;
    int incomplete;
} OpenHistory;

static ULONG open_birth(OpenHistory *h, PFILE_OBJECT file)
{
    unsigned free_slot = 2;
    if (!file || h->incomplete || h->last == 0xffffffffu) h->incomplete = 1;
    for (unsigned i = 0; i < 2; ++i) {
        if (h->current[i].file == file) h->incomplete = 1;
        if (!h->current[i].file) free_slot = i;
    }
    if (free_slot == 2) h->incomplete = 1;
    if (h->incomplete) return 0;
    h->current[free_slot] = (OpenInstance){file, ++h->last};
    return h->last;
}

static ULONG open_identity(OpenHistory *h, PFILE_OBJECT file)
{
    if (!h->incomplete && file) {
        for (unsigned i = 0; i < 2; ++i)
            if (h->current[i].file == file) return h->current[i].birth;
    }
    h->incomplete = 1; /* no matching earlier CREATE */
    return 0;
}

static void open_ended(OpenHistory *h, PFILE_OBJECT file, ULONG birth)
{
    for (unsigned i = 0; i < 2; ++i) {
        if (file && h->current[i].file == file && h->current[i].birth == birth) {
            h->current[i] = (OpenInstance){0};
            return;
        }
    }
    h->incomplete = 1;
}

static void file_lifetime_incomplete_is_unknown(void)
{
    FILE_OBJECT x = {0}, y = {0}, z = {0};
    OpenHistory map = {0};
    expect(!open_identity(&map, &x) && !open_birth(&map, &x));
    map = (OpenHistory){0};
    expect(open_birth(&map, &x) && !open_birth(&map, &x));
    expect(!open_identity(&map, &x));
    map = (OpenHistory){0};
    expect(open_birth(&map, &x) && open_birth(&map, &y) && !open_birth(&map, &z));
    expect(!open_identity(&map, &y));
    map = (OpenHistory){0};
    map.last = 0xfffffffeu;
    expect(open_birth(&map, &x) == 0xffffffffu && !open_birth(&map, &y));
    map = (OpenHistory){0};
    ULONG old = open_birth(&map, &x);
    open_ended(&map, &x, old);
    ULONG next = open_birth(&map, &x);
    expect(old && next && old != next);
    open_ended(&map, &x, old);
    expect(!open_identity(&map, &x));
}

/* The fake lower request is paused and still owns this stack location.
 * Copy an opaque equality result only. No file pointer is serialized. */
static ULONG query_birth(PFILE_OBJECT issuer, OpenHistory *history, int *same_address, PFILE_OBJECT prior)
{
    PIRP query = request(IRP_MJ_DEVICE_CONTROL, 0);
    HLowerPlan plan = delayed(STATUS_NOT_SUPPORTED);
    plan.information = 0;
    query->Stack[0].FileObject = issuer;
    query->Stack[0].Parameters.DeviceIoControl.IoControlCode = 0x00070050u; /* layout query */
    h_plan(query, plan);
    expect(h_dispatch(h_fdo(), query) == STATUS_PENDING);
    HResult pending = h_result(query);
    expect(pending.copied == 1 && pending.forwarded == 1 && pending.completed == 0);
    *same_address = query->Stack[1].FileObject == prior;
    const ULONG birth = open_identity(history, query->Stack[1].FileObject);
    expect(query->Stack[1].FileObject == issuer);
    h_complete_lower(query);
    HResult done = h_result(query);
    expect(done.completed == 1 && done.forwarded == 1 && done.status == STATUS_NOT_SUPPORTED);
    return birth;
}

static void target_file_retire(PFILE_OBJECT file)
{
    target_file_operation(file, IRP_MJ_CLEANUP);
    target_file_operation(file, IRP_MJ_CLOSE);
}

static void begin_after_create_is_not_open_provenance(void)
{
    enum { DRAIN_BYTES = 144 + 8 * 96 };
    UCHAR reference[DRAIN_BYTES + 2 * 144] = {0};
    for (int which = 0; which < 3; ++which) {
        FILE_OBJECT prior = {0}, fresh = {0};
        const int keep = which == 1;
        const int recycle = which == 2;
        PFILE_OBJECT second = recycle ? &prior : &fresh;
        OpenHistory history = {0};
        UCHAR bytes[sizeof(reference)];
        start_fixture(); attach(); start(); create_a();
        PIRP opening = request(IRP_MJ_CREATE, 0);
        HLowerPlan plan = delayed(STATUS_SUCCESS);
        plan.information = 1;
        plan.completion_irql = PASSIVE_LEVEL;
        const ULONG old_birth = open_birth(&history, &prior);
        opening->Stack[0].FileObject = &prior;
        h_plan(opening, plan);
        expect(h_dispatch(h_fdo(), opening) == STATUS_PENDING);
        expect(extension()->BeforeBegin == 1);
        expect_begin_blocked();
        h_complete_lower(opening);
        expect(h_result(opening).completed == 1 && h_result(opening).forwarded == 1);
        expect(h_result(opening).status == STATUS_SUCCESS && h_result(opening).information == 1);
        expect(extension()->BeforeBegin == 0);
        if (!keep) {
            target_file_retire(&prior);
            open_ended(&history, &prior, old_birth);
        }

        CommandResult begin = command(0x8337e000u, 1);
        expect(begin.returned == STATUS_SUCCESS && begin.result.information == 144);
        const ULONG new_birth = open_birth(&history, second);
        expect(old_birth && new_birth && old_birth != new_birth);
        target_file_operation(second, IRP_MJ_CREATE);
        int same_address = 0;
        const ULONG queried = query_birth(keep ? &prior : second, &history, &same_address, &prior);
        h_expect(same_address == (keep || recycle), "lower_query_file_relation");
        h_expect(queried == (keep ? old_birth : new_birth), "lower_query_lifetime");
        target_file_retire(second);
        open_ended(&history, second, new_birth);
        CommandResult drain = command(0x8337e008u, 2);
        CommandResult stop = command(0x8337e00cu, 3);
        expect(drain.returned == STATUS_SUCCESS && drain.result.information == DRAIN_BYTES);
        expect(stop.returned == STATUS_SUCCESS && stop.result.information == 144);
        const UCHAR *records = drain.bytes + 144;
        const UCHAR majors[] = {IRP_MJ_CREATE, IRP_MJ_DEVICE_CONTROL, IRP_MJ_CLEANUP, IRP_MJ_CLOSE};
        for (unsigned i = 0; i < sizeof(majors); ++i) {
            const UCHAR *pair = records + i * 192;
            expect(get32(pair + 16) == 1 && get32(pair + 24) == majors[i]);
            expect(get32(pair + 112) == 2 && get64(pair + 8) == get64(pair + 104));
        }
        expect(get32(records + 192 + 44) == 0x00070050u);
        WinCacheP04Stats state = stats();
        expect(state.observer_state == WIN_CACHE_P04_SEALED &&
               state.attempted == 8 && state.popped == 8 && !state.active_contexts &&
               !state.queued_records && !state.skipped && !state.dropped && !state.fault_mask);
        memcpy(bytes, begin.bytes, 144);
        memcpy(bytes + 144, drain.bytes, DRAIN_BYTES);
        memcpy(bytes + 144 + DRAIN_BYTES, stop.bytes, 144);
        if (!which) memcpy(reference, bytes, sizeof(bytes));
        else h_expect(!memcmp(reference, bytes, sizeof(bytes)), "preexisting_open_has_same_native_view");
        if (keep) {
            target_file_retire(&prior);
            open_ended(&history, &prior, old_birth);
        }
        expect(!history.incomplete && !history.current[0].file && !history.current[1].file);
        finish_fixture();
    }
}

static void begin_boundary_write_visibility(void)
{
    Job write = {0};
    start_fixture(); attach(); start(); create_a();
    write.irp = request(IRP_MJ_WRITE, 0);
    write.label = 1;
    write.device = h_fdo();
    h_plan(write.irp, delayed(STATUS_SUCCESS));
    h_gate_arm(H_SPIN_RELEASE, &extension()->StateLock, write.label);
    P04HostThread *writer = p04_host_thread_start(job_dispatch, &write);
    h_gate_wait();
    expect(!h_count_operation(H_FORWARD, write.irp));
    expect(h_remove_holds(&extension()->RemoveLock) == 1);
    expect_begin_blocked();
    h_gate_release();
    p04_host_thread_join(writer);
    expect(write.result == STATUS_PENDING && h_count_operation(H_FORWARD, write.irp) == 1);
    expect_begin_blocked();
    h_complete_lower(write.irp);
    expect(h_result(write.irp).completed == 1 && h_result(write.irp).marked == 1);
    expect(!h_remove_holds(&extension()->RemoveLock));

    /* The rejected command consumed no session, owner or call ID. */
    close_a(); create_b();
    CommandResult begin = command_for(&file_b, 0x8337e000u, 1);
    expect(begin.returned == STATUS_SUCCESS && begin.result.information == 144);
    boundary_marker(56u << 20);
    PIRP tracked = request(IRP_MJ_WRITE, 0);
    h_plan(tracked, delayed(STATUS_SUCCESS));
    expect(h_dispatch(h_fdo(), tracked) == STATUS_PENDING && stats().active_contexts == 1);
    h_complete_lower(tracked);
    boundary_marker(60u << 20);
    CommandResult drain = command_for(&file_b, 0x8337e008u, 2);
    CommandResult stop = command_for(&file_b, 0x8337e00cu, 3);
    WinCacheP04Stats s = stats();
    expect(drain.returned == STATUS_SUCCESS && drain.result.information == 720);
    expect(get32(drain.bytes + 144 + 2 * 96 + 24) == IRP_MJ_WRITE);
    expect(stop.returned == STATUS_SUCCESS && stop.result.information == 144);
    expect(s.observer_state == WIN_CACHE_P04_SEALED && s.known_mask == 7);
    expect(s.attempted == 6 && s.popped == 6 && !s.active_contexts && !s.queued_records);
    expect(!s.dropped && !s.skipped && !s.fault_mask);
    finish_fixture();
}

/* No command is sent to a disk. The fake lower entry receives the request
 * only after we have sampled what this position can observe before forwarding. */
/* The two requests are independent. A WRITE completing inside a GROW
 * record pair need not have been generated by that control. */
static void grow_submit_order_is_not_forward_order(void)
{
    enum { DRAIN_BYTES = 144 + 8 * 96 };
    UCHAR reference[DRAIN_BYTES + 2 * 144] = {0};
    for (int pause = 0; pause < 2; ++pause) {
        Job grow = {0};
        UCHAR input[16] = {1};
        P04HostThread *thread = NULL;
        HLowerPlan plan = delayed(STATUS_SUCCESS);
        start_fixture(); attach(); start(); create_a();
        CommandResult begin = command(0x8337e000u, 1);
        expect(begin.returned == STATUS_SUCCESS && begin.result.information == 144);
        boundary_marker(56u << 20);
        grow.label = 1; grow.device = h_fdo();
        grow.irp = request(IRP_MJ_DEVICE_CONTROL, 0);
        put64(input + 8, 1048576);
        grow.irp->AssociatedIrp.SystemBuffer = input;
        grow.irp->Stack[0].Parameters.DeviceIoControl.IoControlCode = 0x0007c0d0u;
        grow.irp->Stack[0].Parameters.DeviceIoControl.InputBufferLength = sizeof(input);
        plan.information = 0;
        h_plan(grow.irp, plan);
        if (pause) {
            h_gate_arm(H_SPIN_RELEASE, &extension()->StateLock, grow.label);
            thread = p04_host_thread_start(job_dispatch, &grow);
            h_gate_wait();
        } else {
            grow.result = h_dispatch(grow.device, grow.irp);
        }
        expect(h_count_operation(H_FORWARD, grow.irp) == (pause ? 0u : 1u));
        PIRP write = request(IRP_MJ_WRITE, 0);
        write->Stack[0].Parameters.Write.ByteOffset.QuadPart = 0;
        h_plan(write, delayed(STATUS_SUCCESS));
        expect(h_dispatch(h_fdo(), write) == STATUS_PENDING);
        h_complete_lower(write);
        expect(h_count_operation(H_FORWARD, write) == 1 && h_result(write).completed == 1);
        expect(h_count_operation(H_FORWARD, grow.irp) == (pause ? 0u : 1u));
        if (pause) {
            h_gate_release();
            p04_host_thread_join(thread);
        }
        expect(grow.result == STATUS_PENDING && h_count_operation(H_FORWARD, grow.irp) == 1);
        h_complete_lower(grow.irp);
        boundary_marker(60u << 20);
        CommandResult drain = command(0x8337e008u, 2);
        CommandResult stop = command(0x8337e00cu, 3);
        expect(drain.returned == STATUS_SUCCESS && drain.result.information == DRAIN_BYTES);
        expect(stop.returned == STATUS_SUCCESS && stop.result.information == 144);
        const UCHAR *r = drain.bytes + 144 + 2 * 96;
        expect(get32(r + 44) == 0x0007c0d0u && get32(r + 96 + 24) == IRP_MJ_WRITE);
        expect(get64(r + 8) == get64(r + 3 * 96 + 8));
        expect(get64(r + 96 + 8) == get64(r + 2 * 96 + 8));
        WinCacheP04Stats s = stats();
        expect(s.observer_state == WIN_CACHE_P04_SEALED && !s.fault_mask && !s.skipped && !s.dropped);
        UCHAR bytes[sizeof(reference)];
        memcpy(bytes, begin.bytes, 144);
        memcpy(bytes + 144, drain.bytes, DRAIN_BYTES);
        memcpy(bytes + 144 + DRAIN_BYTES, stop.bytes, 144);
        if (pause) expect(!memcmp(bytes, reference, sizeof(bytes)));
        else memcpy(reference, bytes, sizeof(bytes));
        finish_fixture();
    }
}

static void grow_code_before_lower_call(void)
{
    UCHAR first[96] = {0};
    for (unsigned delta = 1; delta <= 2; ++delta) {
        UCHAR input[16] = {0}, copy[16];
        Job job = {0};
        running_fixture();
        put32(input, 1); /* synthetic partition 1 */
        put64(input + 8, (ULONGLONG)delta << 20);
        memcpy(copy, input, sizeof(copy));
        job.label = 1;
        job.device = h_fdo();
        job.irp = request(IRP_MJ_DEVICE_CONTROL, 0);
        job.irp->AssociatedIrp.SystemBuffer = input;
        job.irp->Stack[0].Parameters.DeviceIoControl.IoControlCode = 0x0007c0d0u;
        job.irp->Stack[0].Parameters.DeviceIoControl.InputBufferLength = sizeof(input);
        HLowerPlan plan = delayed(STATUS_SUCCESS);
        plan.information = 0;
        h_plan(job.irp, plan);
        h_gate_arm(H_SPIN_RELEASE, &extension()->StateLock, job.label);
        P04HostThread *thread = p04_host_thread_start(job_dispatch, &job);
        h_gate_wait();
        CommandResult submit = command(0x8337e008u, 2);
        expect(submit.returned == STATUS_SUCCESS && submit.result.information == 240);
        expect(!h_count_operation(H_FORWARD, job.irp) && stats().active_contexts == 1);
        const UCHAR *r = submit.bytes + 144;
        expect(get32(r + 16) == 1 && get32(r + 24) == IRP_MJ_DEVICE_CONTROL);
        expect(get32(r + 28) == 0 && get32(r + 36) == 1 && get32(r + 44) == 0x0007c0d0u);
        expect(!get32(r + 40) && !get64(r + 48) && !get64(r + 56));
        if (delta == 1) memcpy(first, r, sizeof(first));
        else expect(!memcmp(first, r, sizeof(first)));
        h_gate_release();
        p04_host_thread_join(thread);
        expect(job.result == STATUS_PENDING && h_count_operation(H_FORWARD, job.irp) == 1);
        h_complete_lower(job.irp);
        expect(!memcmp(copy, input, sizeof(input)));
        CommandResult done = command(0x8337e008u, 3);
        expect(done.returned == STATUS_SUCCESS && done.result.information == 240);
        expect(get32(done.bytes + 160) == 2 && get64(done.bytes + 152) == get64(r + 8));
        expect(command(0x8337e00cu, 4).returned == STATUS_SUCCESS);
        expect(stats().observer_state == WIN_CACHE_P04_SEALED && !stats().fault_mask);
        finish_fixture();
    }
}

static void begin_wins_before_dispatch_selection(void)
{
    Job job = {0};
    start_fixture(); attach(); start(); create_a();
    job.irp = request(IRP_MJ_WRITE, 0);
    job.device = h_fdo();
    job.label = 1;
    h_plan(job.irp, delayed(STATUS_SUCCESS));
    h_gate_arm(H_SPIN_ACQUIRE_BEFORE, &extension()->StateLock, job.label);
    P04HostThread *thread = p04_host_thread_start(job_dispatch, &job);
    h_gate_wait();
    expect(h_remove_holds(&extension()->RemoveLock) == 1);
    expect(!h_count_operation(H_FORWARD, job.irp));
    expect(command(0x8337e000u, 1).returned == STATUS_SUCCESS);
    h_gate_release();
    p04_host_thread_join(thread);
    expect(job.result == STATUS_PENDING && h_count_operation(H_FORWARD, job.irp) == 1);
    expect(stats().active_contexts == 1 && extension()->BeforeBegin == 0);
    expect(command(0x8337e00cu, 2).returned == STATUS_SUCCESS);
    expect(stats().observer_state == WIN_CACHE_P04_STOPPING);
    h_complete_lower(job.irp);
    CommandResult drain = command(0x8337e008u, 3);
    expect(drain.returned == STATUS_SUCCESS && drain.result.information == 336);
    expect(get32(drain.bytes + 144 + 24) == IRP_MJ_WRITE);
    expect(get64(drain.bytes + 152) == get64(drain.bytes + 248));
    expect(get64(drain.bytes + 312) == 512 && stats().observer_state == WIN_CACHE_P04_SEALED);
    expect(!stats().active_contexts && !h_remove_holds(&extension()->RemoveLock));
    finish_fixture();
}

static void begin_waits_for_every_earlier_dispatch(void)
{
    const UCHAR major[] = { IRP_MJ_READ, IRP_MJ_WRITE, IRP_MJ_DEVICE_CONTROL,
                            IRP_MJ_INTERNAL_DEVICE_CONTROL, IRP_MJ_FLUSH_BUFFERS };
    const NTSTATUS outcome[] = { STATUS_SUCCESS, STATUS_CANCELLED, STATUS_UNSUCCESSFUL };
    for (unsigned i = 0; i < sizeof(major); ++i) {
        for (unsigned j = 0; j < sizeof(outcome)/sizeof(outcome[0]); ++j) {
            for (unsigned first = 0; first < 2; ++first) {
                start_fixture(); attach(); start(); create_a();
                PIRP earlier[] = {request(major[i], 0), request(IRP_MJ_WRITE, 0)};
                HLowerPlan plan = delayed(outcome[j]);
                plan.cancel = (BOOLEAN)(outcome[j] == STATUS_CANCELLED);
                h_plan(earlier[0], plan);
                h_plan(earlier[1], delayed(STATUS_SUCCESS));
                for (unsigned k = 0; k < 2; ++k)
                    expect(h_dispatch(h_fdo(), earlier[k]) == STATUS_PENDING);
                expect_begin_blocked();
                /* Neither a power completion nor one ordinary completion
                 * retires both outstanding requests. */
                expect(h_dispatch(h_fdo(), request(IRP_MJ_POWER, 0)) == STATUS_SUCCESS);
                h_complete_lower(earlier[first]);
                expect_begin_blocked();
                h_complete_lower(earlier[1 - first]);
                for (unsigned k = 0; k < 2; ++k) {
                    HResult r = h_result(earlier[k]);
                    expect(r.completed == 1 && r.forwarded == 1 && r.marked == 1);
                    expect(r.status == (k ? STATUS_SUCCESS : outcome[j]) && r.information == 512);
                }
                expect(!h_remove_holds(&extension()->RemoveLock));
                expect(command(0x8337e000u, 1).returned == STATUS_SUCCESS);
                finish_fixture();
            }
        }
    }
}

static void begin_counter_is_independent_and_saturates(void)
{
    PIRP a[WIN_CACHE_P04_CONTEXTS + 1];
    start_fixture(); attach(); start(); create_a();
    for (unsigned i = 0; i <= WIN_CACHE_P04_CONTEXTS; ++i) {
        a[i] = request(IRP_MJ_WRITE, 0);
        h_plan(a[i], delayed(STATUS_SUCCESS));
        expect(h_dispatch(h_fdo(), a[i]) == STATUS_PENDING);
    }
    expect_begin_blocked();
    for (unsigned i = 1; i <= WIN_CACHE_P04_CONTEXTS; ++i) h_complete_lower(a[i]);
    expect_begin_blocked();
    h_complete_lower(a[0]);
    expect(command(0x8337e000u, 1).returned == STATUS_SUCCESS && !stats().fault_mask);
    finish_fixture();
    for (int corrupt = 0; corrupt < 2; ++corrupt) {
        start_fixture(); attach(); start(); create_a();
        if (!corrupt) extension()->BeforeBegin = WIN_CACHE_P02_MAX_U64 - 1;
        PIRP irp = request(IRP_MJ_WRITE, 0);
        h_plan(irp, delayed(STATUS_SUCCESS));
        expect(h_dispatch(h_fdo(), irp) == STATUS_PENDING);
        if (corrupt) extension()->BeforeBegin = 0; /* forced underflow */
        h_complete_lower(irp);
        expect(h_result(irp).completed == 1 && h_result(irp).forwarded == 1);
        expect(h_dispatch(h_fdo(), request(IRP_MJ_READ, 0)) == STATUS_SUCCESS);
        expect(extension()->BeforeBegin == WIN_CACHE_P02_MAX_U64);
        expect_begin_blocked();
        finish_fixture();
    }
}

static void begin_does_not_release_earlier_remove_hold(void)
{
    Job completing = {0}, removing = {0};
    start_fixture(); attach(); start(); create_a();
    PDEVICE_OBJECT target = h_fdo();
    P04FilterExtension *ext = extension();
    completing.irp = request(IRP_MJ_WRITE, 0);
    completing.label = 1;
    h_plan(completing.irp, delayed(STATUS_SUCCESS));
    expect(h_dispatch(target, completing.irp) == STATUS_PENDING);
    expect_begin_blocked();
    h_gate_arm(H_SPIN_RELEASE, &ext->StateLock, 1);
    P04HostThread *callback = p04_host_thread_start(job_complete, &completing);
    h_gate_wait();
    /* The lower completion has been observed. The callback has not returned. */
    expect(command(0x8337e000u, 1).returned == STATUS_SUCCESS);
    expect(h_remove_holds(&ext->RemoveLock) == 1 && !stats().active_contexts);
    removing.device = target;
    removing.irp = request(IRP_MJ_PNP, IRP_MN_REMOVE_DEVICE);
    removing.label = 2;
    P04HostThread *remove = p04_host_thread_start(job_dispatch, &removing);
    h_wait_operation(H_ANDWAIT_ENTER, &ext->RemoveLock, 1);
    expect(!h_device_freed(target) && !h_count_operation(H_DETACH, NULL));
    h_gate_release();
    p04_host_thread_join(callback);
    p04_host_thread_join(remove);
    expect(removing.result == STATUS_SUCCESS && h_device_freed(target));
    expect(h_result(completing.irp).completed == 1 && h_result(completing.irp).marked == 1);
    finish_fixture();
}

static void observer_ring_full_does_not_fail_original_io(void)
{
    unsigned i; WinCacheP04Stats s;
    running_fixture();
    for(i=0;i<130;++i) {
        PIRP value=request(IRP_MJ_READ,0);
        expect(h_dispatch(h_fdo(),value)==STATUS_SUCCESS && h_result(value).completed==1);
    }
    s=stats();
    expect(s.attempted==260 && s.dropped==4 && s.queued_records==256 && s.active_contexts==0);
    expect(h_remove_holds(&extension()->RemoveLock)==0); finish_fixture();
}
static void context_retire_reuse_before_old_remove_release(void)
{
    PIRP first, second; Job job={0}; P04HostThread *thread; P04FilterExtension *ext;
    running_fixture(); ext=extension(); first=request(IRP_MJ_READ,0); second=request(IRP_MJ_WRITE,0);
    h_plan(first,delayed(STATUS_SUCCESS)); h_plan(second,delayed(STATUS_SUCCESS));
    expect(h_dispatch(h_fdo(),first)==STATUS_PENDING);
    job.irp=first; job.label=1; h_gate_arm(H_SPIN_RELEASE,&ext->StateLock,1);
    thread=p04_host_thread_start(job_complete,&job); h_gate_wait();
    expect(stats().active_contexts==0 && h_remove_holds(&ext->RemoveLock)==1);
    expect(h_dispatch(h_fdo(),second)==STATUS_PENDING && ext->Callbacks[0].Token.request_id==2);
    h_gate_release(); p04_host_thread_join(thread);
    expect(stats().active_contexts==1 && h_remove_holds(&ext->RemoveLock)==1);
    h_complete_lower(second); expect(stats().attempted==4 && stats().fault_mask==0); finish_fixture();
}
static void remove_wait_case(int observed)
{
    PIRP value, remove; Job job={0}; P04HostThread *thread; PDEVICE_OBJECT target; PIO_REMOVE_LOCK lock;
    running_fixture(); if(!observed) expect(command(0x8337e00cu,2).returned==STATUS_SUCCESS);
    target=h_fdo(); lock=&extension()->RemoveLock;
    value=request(IRP_MJ_READ,0); remove=request(IRP_MJ_PNP,IRP_MN_REMOVE_DEVICE);
    h_plan(value,delayed(STATUS_SUCCESS)); expect(h_dispatch(target,value)==STATUS_PENDING);
    job.device=target; job.irp=remove; job.label=2; thread=p04_host_thread_start(job_dispatch,&job);
    h_wait_operation(H_ANDWAIT_ENTER,lock,1);
    expect(!h_device_freed(target) && h_count_operation(H_DETACH,NULL)==0 && g_P04.Target==NULL);
    h_complete_lower(value); p04_host_thread_join(thread);
    expect(job.result==STATUS_SUCCESS && h_device_freed(target) && h_count_operation(H_DETACH,NULL)==1);
    expect(h_result(remove).installed==0 && h_result(remove).completed==1); finish_fixture();
}
static void remove_waits_for_tracked_completion(void) { remove_wait_case(1); }
static void remove_waits_for_unobserved_completion(void) { remove_wait_case(0); }
static void active_zero_is_not_rundown(void)
{
    PIRP value, remove; Job completing={0},removing={0}; P04HostThread *t1,*t2; P04FilterExtension *ext; PDEVICE_OBJECT target;
    running_fixture(); ext=extension(); target=h_fdo(); value=request(IRP_MJ_READ,0); remove=request(IRP_MJ_PNP,IRP_MN_REMOVE_DEVICE);
    h_plan(value,delayed(STATUS_SUCCESS)); expect(h_dispatch(target,value)==STATUS_PENDING);
    completing.irp=value; completing.label=1; h_gate_arm(H_SPIN_RELEASE,&ext->StateLock,1);
    t1=p04_host_thread_start(job_complete,&completing); h_gate_wait(); expect(stats().active_contexts==0);
    removing.device=target; removing.irp=remove; removing.label=2; t2=p04_host_thread_start(job_dispatch,&removing);
    h_wait_operation(H_ANDWAIT_ENTER,&ext->RemoveLock,1); expect(!h_device_freed(target));
    h_gate_release(); p04_host_thread_join(t1); p04_host_thread_join(t2); expect(h_device_freed(target)); finish_fixture();
}
static void remove_waits_for_control_call_not_open_handle(void)
{
    UCHAR *buffer; PIRP control,remove; Job controlling={0},removing={0}; P04HostThread *t1,*t2;
    P04FilterExtension *ext; PDEVICE_OBJECT target;
    running_fixture(); ext=extension(); target=h_fdo();
    control=prepare_command(&file_a,0x8337e004u,7,2,0,48,144,&buffer); remove=request(IRP_MJ_PNP,IRP_MN_REMOVE_DEVICE);
    controlling.device=h_cdo(); controlling.irp=control; controlling.label=1;
    h_gate_arm(H_SPIN_RELEASE,&g_P04.PublicationLock,1); t1=p04_host_thread_start(job_dispatch,&controlling); h_gate_wait();
    removing.device=target; removing.irp=remove; removing.label=2; t2=p04_host_thread_start(job_dispatch,&removing);
    h_wait_operation(H_ANDWAIT_ENTER,&ext->RemoveLock,1);
    expect(!h_device_freed(target) && h_open_handles()==1);
    h_gate_release(); p04_host_thread_join(t1); p04_host_thread_join(t2);
    expect(controlling.result==STATUS_SUCCESS && h_device_freed(target));
    expect(h_device_delete_pending(h_cdo()) && !h_device_freed(h_cdo())); finish_fixture();
}
static void cdo_close_after_fdo_deleted(void)
{
    PDEVICE_OBJECT target,control; PIRP remove;
    running_fixture(); target=h_fdo(); control=h_cdo(); remove=request(IRP_MJ_PNP,IRP_MN_REMOVE_DEVICE);
    expect(h_dispatch(target,remove)==STATUS_SUCCESS && h_device_freed(target));
    expect(h_device_delete_pending(control) && !h_device_freed(control));
    close_a(); expect(h_device_freed(control)); finish_fixture();
}
static void start_lower_pending_bottom_up(void)
{
    PIRP value; Job job={0}; P04HostThread *thread;
    start_fixture(); attach(); value=request(IRP_MJ_PNP,IRP_MN_START_DEVICE); h_plan(value,delayed(STATUS_SUCCESS));
    job.device=h_fdo(); job.irp=value; job.label=1; thread=p04_host_thread_start(job_dispatch,&job);
    h_wait_operation(H_EVENT_WAIT,NULL,1); expect(extension()->PnpState==0 && h_result(value).completed==0);
    create_a(); expect(command(0x8337e000u,1).returned==STATUS_DEVICE_NOT_READY);
    h_complete_lower(value); p04_host_thread_join(thread);
    expect(job.result==STATUS_SUCCESS && extension()->PnpState==1 && h_result(value).marked==0);
    expect(command(0x8337e000u,1).returned==STATUS_SUCCESS); finish_fixture();
}
static void start_lower_failure(void)
{
    PIRP value; HLowerPlan plan={0,STATUS_UNSUCCESSFUL,STATUS_UNSUCCESSFUL,0xdeadbeef12345678ULL,FALSE,FALSE,DISPATCH_LEVEL};
    start_fixture(); attach(); value=request(IRP_MJ_PNP,IRP_MN_START_DEVICE); h_plan(value,plan);
    expect(h_dispatch(h_fdo(),value)==STATUS_UNSUCCESSFUL && extension()->PnpState==0);
    expect(h_result(value).information==0xdeadbeef12345678ULL && h_result(value).completed==1); finish_fixture();
}
static void cancel_pending(int remove)
{
    PIRP query,cancel,create; Job job={0}; P04HostThread *thread;
    running_fixture(); query=request(IRP_MJ_PNP,(UCHAR)(remove?IRP_MN_QUERY_REMOVE_DEVICE:IRP_MN_QUERY_STOP_DEVICE));
    expect(h_dispatch(h_fdo(),query)==STATUS_SUCCESS);
    cancel=request(IRP_MJ_PNP,(UCHAR)(remove?IRP_MN_CANCEL_REMOVE_DEVICE:IRP_MN_CANCEL_STOP_DEVICE));
    h_plan(cancel,delayed(STATUS_SUCCESS)); job.device=h_fdo(); job.irp=cancel; job.label=1;
    thread=p04_host_thread_start(job_dispatch,&job); h_wait_operation(H_EVENT_WAIT,NULL,1);
    expect(extension()->PnpState==(remove?4u:2u));
    if(remove) { create=request(IRP_MJ_CREATE,0); expect(!NT_SUCCESS(h_dispatch(h_fdo(),create)) && h_result(create).forwarded==0); }
    h_complete_lower(cancel); p04_host_thread_join(thread);
    expect(job.result==STATUS_SUCCESS && extension()->PnpState==1 && h_result(cancel).marked==0); finish_fixture();
}
static void cancel_remove_lower_pending_bottom_up(void) { cancel_pending(1); }
static void cancel_stop_lower_pending_bottom_up(void) { cancel_pending(0); }
static void spurious_cancels(void)
{
    PIRP first,second; running_fixture(); first=request(IRP_MJ_PNP,IRP_MN_CANCEL_REMOVE_DEVICE);
    second=request(IRP_MJ_PNP,IRP_MN_CANCEL_STOP_DEVICE);
    expect(h_dispatch(h_fdo(),first)==STATUS_SUCCESS && h_dispatch(h_fdo(),second)==STATUS_SUCCESS);
    expect(extension()->PnpState==1 && stats().observer_state==1 && stats().skipped==2); finish_fixture();
}
static void query_stop_resource_free_forward(void)
{
    PIRP query,value,cancel; HLowerPlan plan={0,STATUS_UNSUCCESSFUL,STATUS_UNSUCCESSFUL,0x123456789abcdef0ULL,FALSE,FALSE,DISPATCH_LEVEL};
    running_fixture(); query=request(IRP_MJ_PNP,IRP_MN_QUERY_STOP_DEVICE); h_plan(query,plan);
    expect(h_dispatch(h_fdo(),query)==STATUS_UNSUCCESSFUL && extension()->PnpState==2);
    value=request(IRP_MJ_READ,0); expect(h_dispatch(h_fdo(),value)==STATUS_SUCCESS && h_result(value).forwarded==1);
    expect(h_result(query).information==0x123456789abcdef0ULL);
    cancel=request(IRP_MJ_PNP,IRP_MN_CANCEL_STOP_DEVICE); expect(h_dispatch(h_fdo(),cancel)==STATUS_SUCCESS);
    expect(extension()->PnpState==1); finish_fixture();
}
static void stop_preserves_late_callback_state(void)
{
    PIRP value,stop,restarted; WinCacheP04Stats s;
    running_fixture(); value=request(IRP_MJ_READ,0); h_plan(value,delayed(STATUS_SUCCESS));
    expect(h_dispatch(h_fdo(),value)==STATUS_PENDING); stop=request(IRP_MJ_PNP,IRP_MN_STOP_DEVICE);
    expect(h_dispatch(h_fdo(),stop)==STATUS_SUCCESS && extension()->PnpState==3);
    s=stats(); expect(s.observer_state==2 && s.active_contexts==1 && s.skipped==1);
    h_complete_lower(value); expect(stats().observer_state==3 && stats().active_contexts==0);
    restarted=request(IRP_MJ_PNP,IRP_MN_START_DEVICE); expect(h_dispatch(h_fdo(),restarted)==STATUS_SUCCESS);
    expect(extension()->PnpState==1 && stats().observer_state==3 && stats().skipped==1); finish_fixture();
}
static void surprise_then_remove(void)
{
    PIRP value,surprise; running_fixture(); value=request(IRP_MJ_READ,0); h_plan(value,delayed(STATUS_SUCCESS));
    expect(h_dispatch(h_fdo(),value)==STATUS_PENDING); surprise=request(IRP_MJ_PNP,IRP_MN_SURPRISE_REMOVAL);
    expect(h_dispatch(h_fdo(),surprise)==STATUS_SUCCESS && extension()->PnpState==5);
    expect(h_count_operation(H_DETACH,NULL)==0 && stats().active_contexts==1);
    h_complete_lower(value); finish_fixture();
}
static void remove_without_start(void) { start_fixture(); attach(); finish_fixture(); }
static void cancel_remove_restores_not_started(void)
{
    PIRP query,cancel;
    start_fixture(); attach(); query=request(IRP_MJ_PNP,IRP_MN_QUERY_REMOVE_DEVICE);
    cancel=request(IRP_MJ_PNP,IRP_MN_CANCEL_REMOVE_DEVICE);
    expect(h_dispatch(h_fdo(),query)==STATUS_SUCCESS && extension()->PnpState==4);
    expect(h_dispatch(h_fdo(),cancel)==STATUS_SUCCESS && extension()->PnpState==0);
    expect(stats().observer_state==0 && stats().fault_mask==0); finish_fixture();
}
static void removed_binding_never_rebinds(void)
{
    PIRP remove; unsigned creates;
    start_fixture(); attach(); remove=request(IRP_MJ_PNP,IRP_MN_REMOVE_DEVICE);
    expect(h_dispatch(h_fdo(),remove)==STATUS_SUCCESS && g_P04.Binding==P04_RETIRED);
    creates=h_count_operation(H_CREATE_FDO,NULL);
    expect(P04AddDevice(h_driver(),h_pdo())==STATUS_SUCCESS && h_count_operation(H_CREATE_FDO,NULL)==creates);
    expect(g_P04.Target==NULL); finish_fixture();
}
static void power_dispatch_irql_matrix(void)
{
    KIRQL level;
    for(level=0;level<=2;++level) {
        PIRP value; running_fixture(); value=request(IRP_MJ_POWER,2); h_set_irql(level);
        expect(h_dispatch(h_fdo(),value)==STATUS_SUCCESS); h_set_irql(PASSIVE_LEVEL);
        expect(h_result(value).installed==1 && h_count_operation(H_EVENT_WAIT,NULL)==0 && stats().skipped==1);
        finish_fixture();
    }
}
static void usage_case(ULONG type, BOOLEAN in_path, int started)
{
    PIRP value; ULONG flags; HLowerPlan plan={0,STATUS_UNSUCCESSFUL,STATUS_UNSUCCESSFUL,0xfedcba9876543210ULL,FALSE,FALSE,DISPATCH_LEVEL};
    start_fixture(); attach(); if(started) { start(); create_a(); expect(command(0x8337e000u,1).returned==STATUS_SUCCESS); }
    flags=h_fdo()->Flags; value=request(IRP_MJ_PNP,IRP_MN_DEVICE_USAGE_NOTIFICATION);
    value->Stack[0].Parameters.UsageNotification.Type=(DEVICE_USAGE_NOTIFICATION_TYPE)type;
    value->Stack[0].Parameters.UsageNotification.InPath=in_path; h_plan(value,plan);
    if(in_path) {
        h_expect(h_dispatch(h_fdo(),value)==STATUS_UNSUCCESSFUL, "handled_usage_veto_failure_status");
        expect(h_result(value).forwarded==0);
        expect(h_result(value).information==0xfedcba9876543210ULL);
        expect((stats().fault_mask&0x100u)!=0 && stats().skipped==(started?1u:0u));
    } else {
        expect(h_dispatch(h_fdo(),value)==STATUS_UNSUCCESSFUL && h_result(value).forwarded==1);
        expect(h_result(value).information==0xfedcba9876543210ULL && (stats().fault_mask&0x100u)==0);
    }
    expect(h_fdo()->Flags==flags);
    if(!started && in_path) { start(); create_a(); expect(command(0x8337e000u,1).returned!=STATUS_SUCCESS && stats().observer_state==0); }
    finish_fixture();
}
static void usage_0_through_7_true_false(void)
{ ULONG type; for(type=0;type<=7;++type) { usage_case(type,FALSE,1); usage_case(type,TRUE,1); } }
static void usage_future_true_false(void) { usage_case(0x7fffffffu,FALSE,1); usage_case(0x7fffffffu,TRUE,1); }
static void usage_noncanonical_boolean_true(void)
{ ULONG type; for(type=0;type<=7;++type) usage_case(type,2,1); usage_case(0x7fffffffu,2,1); }
static void usage_postdisplay_before_start(void) { usage_case(5,TRUE,0); }
static void control_buffer_alias_and_truncation(void)
{
    UCHAR *bytes; PIRP value; CommandResult result; WinCacheP04Stats before;
    running_fixture(); value=request(IRP_MJ_READ,0); expect(h_dispatch(h_fdo(),value)==STATUS_SUCCESS); before=stats();
    value=prepare_command(&file_a,0x8337e008u,7,2,16,48,1679,&bytes);
    expect(h_dispatch(h_cdo(),value)==STATUS_BUFFER_TOO_SMALL && h_result(value).information==0);
    expect(stats().queued_records==before.queued_records && extension()->LastCallId==1 && memcmp(bytes,"WCHP04RQ",8)==0);
    value=prepare_command(&file_a,0x8337e004u,7,2,0,47,144,&bytes);
    expect(h_dispatch(h_cdo(),value)==STATUS_INVALID_PARAMETER && extension()->LastCallId==1);
    result=command(0x8337e008u,2); expect(result.returned==STATUS_SUCCESS && get64(result.bytes+32)==7 && get64(result.bytes+48)==2);
    expect(get32(result.bytes+24)==2 && get64(result.bytes+96)==2);
    result=command(0x8337e004u,2); expect(result.returned==STATUS_INVALID_PARAMETER && result.result.information==0); finish_fixture();
}
static void control_second_fileobject_denied(void)
{
    running_fixture(); expect(file_irp(&file_b,IRP_MJ_CREATE)==STATUS_SHARING_VIOLATION);
    expect(command_for(&file_b,0x8337e004u,2).returned==STATUS_ACCESS_DENIED);
    expect(extension()->LastCallId==1); finish_fixture();
}
static void control_cleanup_during_remove(void)
{
    PIRP value,remove; Job job={0}; P04HostThread *thread; PIO_REMOVE_LOCK lock;
    running_fixture(); lock=&extension()->RemoveLock; value=request(IRP_MJ_READ,0); remove=request(IRP_MJ_PNP,IRP_MN_REMOVE_DEVICE);
    h_plan(value,delayed(STATUS_SUCCESS)); expect(h_dispatch(h_fdo(),value)==STATUS_PENDING);
    job.device=h_fdo(); job.irp=remove; job.label=2; thread=p04_host_thread_start(job_dispatch,&job);
    h_wait_operation(H_ANDWAIT_ENTER,lock,1);
    expect(file_irp(&file_a,IRP_MJ_CLEANUP)==STATUS_SUCCESS && h_remove_holds(lock)==1);
    h_complete_lower(value); p04_host_thread_join(thread); finish_fixture();
}
static void cleanup_before_begin_no_session(void)
{
    Job job={0}; P04HostThread *thread; UCHAR *bytes;
    start_fixture(); attach(); start(); create_a();
    job.device=h_cdo(); job.label=1; job.irp=prepare_command(&file_a,0x8337e000u,7,1,0,48,144,&bytes);
    h_gate_arm(H_SPIN_ACQUIRE_BEFORE,&g_P04.PublicationLock,1); thread=p04_host_thread_start(job_dispatch,&job); h_gate_wait();
    expect(file_irp(&file_a,IRP_MJ_CLEANUP)==STATUS_SUCCESS);
    h_gate_release(); p04_host_thread_join(thread);
    expect(job.result==STATUS_ACCESS_DENIED && stats().observer_state==0 && stats().fault_mask==0 && extension()->LastCallId==0);
    finish_fixture();
}
static void begin_before_cleanup_stops_session(void)
{
    running_fixture(); expect(file_irp(&file_a,IRP_MJ_CLEANUP)==STATUS_SUCCESS);
    expect(stats().observer_state==3 && (stats().fault_mask&0x20u)!=0 && extension()->LastCallId==1);
    expect(command(0x8337e004u,2).returned==STATUS_ACCESS_DENIED); finish_fixture();
}
static void close_before_begin_does_not_poison_session(void)
{
    start_fixture(); attach(); start(); create_a(); close_a();
    expect(stats().observer_state==0 && stats().fault_mask==0 && extension()->LastCallId==0);
    create_b(); expect(command_for(&file_b,0x8337e000u,1).returned==STATUS_SUCCESS); finish_fixture();
}
static void control_old_close_preserves_new_owner(void)
{
    start_fixture(); attach(); start(); create_a(); expect(file_irp(&file_a,IRP_MJ_CLEANUP)==STATUS_SUCCESS);
    create_b(); expect(command_for(&file_b,0x8337e000u,1).returned==STATUS_SUCCESS);
    expect(file_irp(&file_a,IRP_MJ_CLOSE)==STATUS_SUCCESS); open_a=0;
    expect(command_for(&file_b,0x8337e004u,2).returned==STATUS_SUCCESS);
    expect(command_for(&file_a,0x8337e004u,3).returned==STATUS_ACCESS_DENIED);
    expect(stats().observer_state==1 && stats().fault_mask==0); finish_fixture();
}

#ifdef P04_LAB_REQUIRE_TOP
static void top_required_on_begin(void)
{
    start_fixture(); attach(); start(); create_a();
    h_set_above(1);
    h_expect(command(0x8337e000u, 1).returned == STATUS_DEVICE_NOT_READY, "top_mismatch_accepted");
    expect(!extension()->LastCallId && stats().observer_state == WIN_CACHE_P04_UNARMED);
    expect(!((P04ControlExtension *)h_cdo()->DeviceExtension)->Owner);
    expect(h_count_operation(H_TOP_RELEASE, NULL) == 1 && !h_remove_holds(&extension()->RemoveLock));
    boundary_marker(56u << 20);
    expect(stats().attempted == 0);
    finish_fixture();

    running_fixture();
    expect(h_count_operation(H_TOP_RELEASE, h_fdo()) == 1);
    h_set_above(1);
    expect(command(0x8337e000u, 1).returned == STATUS_INVALID_DEVICE_STATE);
    expect(command(0x8337e00cu, 2).returned == STATUS_SUCCESS);
    expect(h_count_operation(H_TOP_SAMPLE, NULL) == 2);
    finish_fixture();
}

static void top_sample_is_not_a_lease(void)
{
    start_fixture(); attach(); start(); create_a();
    Job begin = {0};
    UCHAR *buffer;
    begin.device = h_cdo(); begin.label = 1;
    begin.irp = prepare_command(&file_a, 0x8337e000u, 7, 1, 0, 48, 144, &buffer);
    h_gate_arm(H_TOP_SAMPLE, h_fdo(), 1);
    P04HostThread *thread = p04_host_thread_start(job_dispatch, &begin);
    h_gate_wait();
    h_set_above(1); /* A simulated attachment after sampling. */
    h_gate_release();
    p04_host_thread_join(thread);
    expect(begin.result == STATUS_SUCCESS && h_count_operation(H_TOP_RELEASE, h_fdo()) == 1);
    expect(command(0x8337e00cu, 2).returned == STATUS_SUCCESS);
    finish_fixture();
}

static void top_sample_loses_owner_or_target(void)
{
    for (int remove = 0; remove <= 1; ++remove) {
        start_fixture(); attach(); start(); create_a();
        Job begin = {0}, deletion = {0};
        UCHAR *buffer;
        P04HostThread *other = NULL;
        begin.device = h_cdo(); begin.label = 1;
        begin.irp = prepare_command(&file_a, 0x8337e000u, 7, 1, 0, 48, 144, &buffer);
        PDEVICE_OBJECT target = h_fdo();
        h_gate_arm(H_TOP_SAMPLE, target, 1);
        P04HostThread *thread = p04_host_thread_start(job_dispatch, &begin);
        h_gate_wait();
        if (remove) {
            deletion.device = target; deletion.label = 2;
            deletion.irp = request(IRP_MJ_PNP, IRP_MN_REMOVE_DEVICE);
            other = p04_host_thread_start(job_dispatch, &deletion);
            h_wait_operation(H_ANDWAIT_ENTER, &extension()->RemoveLock, 1);
            expect(!h_device_freed(target));
        } else {
            expect(file_irp(&file_a, IRP_MJ_CLEANUP) == STATUS_SUCCESS);
        }
        h_gate_release();
        p04_host_thread_join(thread);
        if (remove) p04_host_thread_join(other);
        expect(begin.result == (remove ? STATUS_DELETE_PENDING : STATUS_ACCESS_DENIED));
        expect(h_result(begin.irp).information == 0 && h_count_operation(H_TOP_RELEASE, target) == 1);
        expect(!((P04ControlExtension *)h_cdo()->DeviceExtension)->Owner);
        if (remove) expect(h_device_freed(target));
        else expect(!extension()->LastCallId && stats().observer_state == WIN_CACHE_P04_UNARMED);
        finish_fixture();
    }
}
#endif

#define RUN(name) do { name(); pass(#name); } while (0)
int main(void)
{
#ifdef P04_LAB_REQUIRE_TOP
    RUN(top_required_on_begin);
    RUN(top_sample_loses_owner_or_target);
    RUN(top_sample_is_not_a_lease);
#endif
    RUN(add_absent_no_attach); RUN(add_malformed_no_attach); RUN(add_mismatch_no_attach); RUN(add_exact_once);
    RUN(add_concurrent_exact_single_claim); RUN(add_create_fdo_failure); RUN(add_create_cdo_failure);
    RUN(add_link_failure); RUN(add_attach_failure); RUN(add_inline_dispatch_before_return);
    RUN(io_inline_success); RUN(io_inline_complete_pending_return); RUN(io_inline_return_after_target_freed);
    RUN(io_delayed_completion); RUN(io_cancel_and_error);
    RUN(observer_no_context_release_only); RUN(observer_stopped_release_only); RUN(observer_ring_full_does_not_fail_original_io);
    RUN(begin_boundary_write_visibility);
    RUN(grow_code_before_lower_call);
    RUN(grow_submit_order_is_not_forward_order);
    RUN(stop_selection_boundary);
    RUN(begin_wins_before_dispatch_selection);
    RUN(begin_waits_for_every_earlier_dispatch); RUN(begin_counter_is_independent_and_saturates);
    RUN(begin_after_create_is_not_open_provenance); RUN(file_lifetime_incomplete_is_unknown);
    RUN(begin_does_not_release_earlier_remove_hold);
    RUN(context_retire_reuse_before_old_remove_release);
    RUN(remove_waits_for_tracked_completion); RUN(remove_waits_for_unobserved_completion); RUN(active_zero_is_not_rundown);
    RUN(remove_waits_for_control_call_not_open_handle); RUN(cdo_close_after_fdo_deleted);
    RUN(start_lower_pending_bottom_up); RUN(start_lower_failure); RUN(cancel_remove_lower_pending_bottom_up);
    RUN(cancel_stop_lower_pending_bottom_up); RUN(spurious_cancels); RUN(query_stop_resource_free_forward);
    RUN(stop_preserves_late_callback_state); RUN(surprise_then_remove); RUN(remove_without_start);
    RUN(cancel_remove_restores_not_started); RUN(removed_binding_never_rebinds);
    RUN(power_dispatch_irql_matrix); RUN(usage_0_through_7_true_false); RUN(usage_future_true_false);
    RUN(usage_noncanonical_boolean_true); RUN(usage_postdisplay_before_start); RUN(control_buffer_alias_and_truncation);
    RUN(control_second_fileobject_denied); RUN(control_cleanup_during_remove); RUN(cleanup_before_begin_no_session);
    RUN(begin_before_cleanup_stops_session); RUN(close_before_begin_does_not_poison_session); RUN(control_old_close_preserves_new_owner);
    h_destroy(); printf("P04_SUITE_PASS suite=driver cases=%u\n",passed); return 0;
}
