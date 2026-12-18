/*
 * #113. A new process and one generation per case. One local pipe read
 * stands in for a fill source. No device, disk file, cache or service.
 * "claim", "lower" and "flush" are decisions only. The only WriteFile
 * sends a fixed pattern to this process's own pipe to complete that read.
 */
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <bcrypt.h>
#include <stdio.h>
#include <string.h>

enum { Size = 4096, Limit = 3000, Generation = 1, Parent = 9 };
static SRWLOCK cut = SRWLOCK_INIT;
static HANDLE input, peer, queue, go, issued, release, dropped, leave;
static OVERLAPPED connect_op, source;
static HANDLE late_event;
static const ULONG_PTR key = ((ULONG_PTR)Generation << 16) | Parent;
static BYTE buffer[Size], fixture[Size], next_stage[Size];
static struct {
    int stopped, sent, unsent, producer_gone, packet, success;
    int calls, claimed, lower, staged, abandoned;
} job;

static void fail(int line, DWORD err)
{
    fprintf(stderr, "held at %d win32=%lu\n", line, err);
    /* Process-lifetime storage. Never make a failed operation reusable. */
    ExitProcess(2);
}
#define REQUIRE(x) do { if (!(x)) fail(__LINE__,GetLastError()); } while (0)

static void wait_for(HANDLE h)
{
    REQUIRE(WaitForSingleObject(h, Limit) == WAIT_OBJECT_0);
}

static HANDLE once(void)
{
    HANDLE h = CreateEventW(NULL, TRUE, FALSE, NULL);
    REQUIRE(h != NULL);
    return h;
}

static void setup(void)
{
    DWORD salt[4], client = 0, server = 0, n = 0;
    WCHAR name[96];
    BOOL ok;
    REQUIRE(BCryptGenRandom(NULL, (PUCHAR)salt, sizeof(salt), BCRYPT_USE_SYSTEM_PREFERRED_RNG) == 0);
    REQUIRE(swprintf_s(name, ARRAYSIZE(name), L"\\\\.\\pipe\\d01-src-%08lx%08lx%08lx%08lx",
                       salt[0],salt[1],salt[2],salt[3]) > 0);
    input = CreateNamedPipeW(name, PIPE_ACCESS_INBOUND | FILE_FLAG_FIRST_PIPE_INSTANCE |
                             FILE_FLAG_OVERLAPPED, PIPE_TYPE_BYTE | PIPE_WAIT |
                             PIPE_REJECT_REMOTE_CLIENTS, 1, Size, Size, Limit, NULL);
    REQUIRE(input != INVALID_HANDLE_VALUE);
    connect_op.hEvent = once();
    ok = ConnectNamedPipe(input, &connect_op);
    REQUIRE(!ok && GetLastError() == ERROR_IO_PENDING);
    peer = CreateFileW(name, GENERIC_WRITE, 0, NULL, OPEN_EXISTING,
                       SECURITY_SQOS_PRESENT | SECURITY_ANONYMOUS, NULL);
    REQUIRE(peer != INVALID_HANDLE_VALUE);
    wait_for(connect_op.hEvent);
    REQUIRE(GetOverlappedResult(input, &connect_op, &n, FALSE));
    REQUIRE(GetNamedPipeClientProcessId(input, &client) && client == GetCurrentProcessId());
    REQUIRE(GetNamedPipeServerProcessId(peer, &server) && server == GetCurrentProcessId());
    REQUIRE(CloseHandle(connect_op.hEvent));
    queue = CreateIoCompletionPort(input, NULL, key, 1);
    REQUIRE(queue != NULL);
    go = once(); issued = once(); release = once(); dropped = once(); leave = once();
    memset(fixture, 0x5a, Size);
    memset(buffer, 0xcc, Size);
    memset(next_stage, 0xa5, Size);
}

static DWORD WINAPI producer(void *unused)
{
    (void)unused;
    wait_for(go);
    /* No wait for data or callback under this lock. This local pipe has
     * no writer yet and must report PENDING. Never copy this lock-across-
     * call convention to a kernel driver. */
    AcquireSRWLockExclusive(&cut);
    if (job.stopped) {
        job.unsent = 1;
    } else {
        BOOL ok;
        ++job.calls;
        ok = ReadFile(input, buffer, Size, NULL, &source);
        REQUIRE(!ok && GetLastError() == ERROR_IO_PENDING);
        job.sent = 1;
    }
    ReleaseSRWLockExclusive(&cut);
    REQUIRE(SetEvent(issued));
    wait_for(release);
    AcquireSRWLockExclusive(&cut);
    REQUIRE(job.unsent != job.sent && !job.producer_gone);
    /* Last use of the request by this producer. No read of the pending
     * OVERLAPPED or its payload. Thread exit is not the release receipt. */
    job.producer_gone = 1;
    ReleaseSRWLockExclusive(&cut);
    REQUIRE(SetEvent(dropped));
    wait_for(leave);
    return 0;
}

static int reusable(void)
{
    return job.producer_gone && (job.unsent || (job.sent && job.packet));
}

static int may_claim(void)
{
    return job.stopped && !job.abandoned && reusable() && (job.unsent || job.success) && !job.claimed;
}

static void probe(void)
{
    int store;
    AcquireSRWLockExclusive(&cut);
    store = !job.stopped && reusable() && job.success;
    if (store) {
        REQUIRE(!job.staged && !memcmp(buffer, fixture, Size));
        memcpy(next_stage, buffer, Size);
        job.staged = Size;
    }
    printf("probe %d %d %d %d\n", reusable(), store, may_claim(), job.lower);
    ReleaseSRWLockExclusive(&cut);
}

static void stop(void)
{
    AcquireSRWLockExclusive(&cut);
    job.stopped = 1;
    ReleaseSRWLockExclusive(&cut);
    puts("stop");
    probe();
}

static void start_read(int skip)
{
    DWORD bytes = 0;
    ULONG_PTR value = 0;
    OVERLAPPED *op = NULL;
    BOOL ok;
    REQUIRE(SetEvent(go));
    wait_for(issued);
    AcquireSRWLockShared(&cut);
    REQUIRE(job.sent == !skip && job.unsent == skip && job.calls == !skip);
    ReleaseSRWLockShared(&cut);
    if (skip) {
        puts("unsent");
        probe();
        return;
    }
    printf("pending %lu\n", (DWORD)ERROR_IO_PENDING);
    ok = GetQueuedCompletionStatus(queue, &bytes, &value, &op, 0);
    REQUIRE(!ok && !op && GetLastError() == WAIT_TIMEOUT);
    printf("empty %lu\n", (DWORD)WAIT_TIMEOUT);
}

static void release_producer(void)
{
    REQUIRE(SetEvent(release));
    wait_for(dropped);
    puts("producer");
    probe();
}

static void collect(int cancel)
{
    DWORD bytes = 0, status;
    ULONG_PTR value = 0;
    OVERLAPPED *op = NULL;
    BOOL ok;
    if (cancel) {
        REQUIRE(CancelIoEx(input, &source));
        puts("cancel-request");
        probe();
    } else {
        REQUIRE(WriteFile(peer, fixture, Size, &bytes, NULL) && bytes == Size);
        if (job.abandoned) {
            /* An ordinary event, with no IOCP suppression bit. Observe a
             * completed operation while its packet has yet to be consumed.
             * Neither signal nor failed cancellation releases this context. */
            wait_for(late_event);
            puts("event");
            BOOL requested = CancelIoEx(input, &source);
            DWORD error = requested ? ERROR_SUCCESS : GetLastError();
            REQUIRE(!requested && error == ERROR_NOT_FOUND);
            printf("not-found %lu\n", error);
            probe();
        }
    }
    bytes = MAXDWORD;
    ok = GetQueuedCompletionStatus(queue, &bytes, &value, &op, Limit);
    status = ok ? ERROR_SUCCESS : GetLastError();
    REQUIRE(op == &source && value == key);
    if (cancel) {
        REQUIRE(status == ERROR_OPERATION_ABORTED && !bytes);
    } else {
        REQUIRE(status == ERROR_SUCCESS && bytes == Size && !memcmp(buffer, fixture, Size));
    }
    AcquireSRWLockExclusive(&cut);
    REQUIRE(job.sent && !job.packet);
    job.packet = 1;
    job.success = !cancel;
    ReleaseSRWLockExclusive(&cut);
    printf("packet %lu %lu\n", status, bytes);
    probe();
}

static void finish(HANDLE thread)
{
    DWORD n = 0, result = MAXDWORD;
    ULONG_PTR value = 0;
    OVERLAPPED *op = NULL;
    HANDLE handles[] = {thread, go, issued, release, dropped, leave, peer, input, queue};
    REQUIRE(SetEvent(leave));
    wait_for(thread);
    REQUIRE(GetExitCodeThread(thread, &result) && !result);
    REQUIRE(!GetQueuedCompletionStatus(queue, &n, &value, &op, 0) && !op && GetLastError()==WAIT_TIMEOUT);
    REQUIRE(reusable());
    if (late_event) REQUIRE(CloseHandle(late_event));
    for (size_t i=0; i<ARRAYSIZE(handles); ++i) REQUIRE(CloseHandle(handles[i]));
    for (int i=0; i<Size; ++i) REQUIRE(next_stage[i] == (job.staged ? fixture[i] : 0xa5));
    printf("end %d %d %d\n", job.calls, job.packet, job.staged);
}

int main(int argc, char **argv)
{
    if (argc!=2) return 2;
    const int withdraw = !strcmp(argv[1],"withdraw"), first = !strcmp(argv[1],"packet-first");
    const int cancel = !strcmp(argv[1],"cancel"), warm = !strcmp(argv[1],"warm");
    const int late = !strcmp(argv[1],"late-cancel");
    if (!late && !withdraw && !first && !cancel && !warm && strcmp(argv[1],"producer-first")) return 2;
    setup();
    if (late) source.hEvent = late_event = once();
    printf("case %s\nreserve %d %d\n", argv[1], Generation, Parent);
    HANDLE thread = CreateThread(NULL, 0, producer, NULL, 0, NULL);
    REQUIRE(thread != NULL);
    if (withdraw) stop();
    start_read(withdraw);
    if (!withdraw && !warm) stop();
    if (late) {
        /* Service authority loss is simulated. The I/O is real. */
        AcquireSRWLockExclusive(&cut);
        job.abandoned = 1;
        ReleaseSRWLockExclusive(&cut);
        puts("owner-lost");
    }
    if (first || late) collect(0);
    release_producer();
    if (!withdraw && !first && !late) collect(cancel);
    if (!warm && !cancel && !late) {
        REQUIRE(may_claim());
        job.claimed = 1;
        puts("claim");
        probe();
        job.lower = 1;
        puts("lower");
        probe();
    }
    finish(thread);
    return 0;
}
