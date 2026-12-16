/* Windows host only. Use check_pending.py in a fresh NTFS directory.
 * Never opens a volume, issues an FSCTL or loads a driver. */
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <stdio.h>
#include <stdlib.h>
#include <wchar.h>

enum { LimitMs = 3000, Share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE };
typedef struct {
    HANDLE file;
    OVERLAPPED ov;
    DWORD notice[256];
    BOOL pending;
    DWORD expected_bytes;
    BOOL cancel_accepted, aborted;
} Request;

/* All storage submitted to the kernel survives until a matched completion.
 * A failed child exits with its storage intact. No timeouts enable progress. */
static Request requests[4];
static HANDLE port, blocker, marker;
static OVERLAPPED held;
static int released, queried, cancelled;

static void fail(int line, DWORD error)
{
    fprintf(stderr, "pending host check stopped at %d, Win32 %lu\n", line, error);
    for (int i = 1; i <= 3; ++i) {
        if (requests[i].pending) (void)CancelIoEx(requests[i].file, &requests[i].ov);
    }
    ExitProcess(2);
}

#define CHECK(expr) do { if (!(expr)) fail(__LINE__, GetLastError()); } while (0)

static void record(const char *name, DWORD key, DWORD status, DWORD bytes)
{
    LARGE_INTEGER tick;
    CHECK(QueryPerformanceCounter(&tick));
    CHECK(printf("%lld %s %lu %lu %lu\n", tick.QuadPart, name, key, status, bytes) > 0);
    CHECK(fflush(stdout) == 0);
}

static void bind_request(DWORD key, HANDLE file)
{
    Request *r = &requests[key];
    CHECK(file != INVALID_HANDLE_VALUE);
    r->file = file;
    r->ov.hEvent = CreateEventW(NULL, TRUE, FALSE, NULL);
    CHECK(r->ov.hEvent && !((ULONG_PTR)r->ov.hEvent & 1));
    CHECK(CreateIoCompletionPort(file, port, key, 0) == port);
}

static void watch(DWORD key, PCWSTR path)
{
    Request *r = &requests[key];
    CHECK(CreateDirectoryW(path, NULL));
    bind_request(key, CreateFileW(path, FILE_LIST_DIRECTORY, FILE_SHARE_READ | FILE_SHARE_WRITE,
        NULL, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT |
        FILE_FLAG_OVERLAPPED, NULL));
    CHECK(ReadDirectoryChangesW(r->file, r->notice, sizeof(r->notice), FALSE,
        FILE_NOTIFY_CHANGE_FILE_NAME, NULL, &r->ov, NULL));
    r->pending = TRUE;
    record("watch", key, 0, 0);
}

static void expect_empty(void)
{
    LPOVERLAPPED ov = NULL;
    ULONG_PTR key = 0;
    DWORD bytes = 0;
    BOOL ok = GetQueuedCompletionStatus(port, &bytes, &key, &ov, 0);
    DWORD err = ok ? 0 : GetLastError();
    CHECK(!ok && !ov && err == WAIT_TIMEOUT);
    record("empty", 0, err, 0);
}

static DWORD terminal(DWORD expected, DWORD status)
{
    ULONG_PTR key = 0;
    LPOVERLAPPED ov = NULL;
    DWORD bytes = 0;
    BOOL ok = GetQueuedCompletionStatus(port, &bytes, &key, &ov, LimitMs);
    DWORD err = ok ? 0 : GetLastError();
    if (!ov) fail(__LINE__, err);
    const int defer_log = expected == 0;
    if (defer_log) {
        CHECK(key == 1 || key == 3);
        expected = (DWORD)key;
    }
    Request *r = &requests[expected];
    CHECK(r->pending && key == expected && ov == &r->ov);
    r->pending = FALSE;
    if (!defer_log) record("terminal", expected, err, bytes);
    if (r->cancel_accepted && err == ERROR_OPERATION_ABORTED) {
        CHECK(!ok && bytes == 0);
        r->aborted = TRUE;
        return expected;
    }
    CHECK(err == status && (!!ok == !status));
    if (expected == 2) {
        const FILE_NOTIFY_INFORMATION *n = (const FILE_NOTIFY_INFORMATION *)r->notice;
        const WCHAR name[] = L"done";
        const DWORD size = sizeof(name) - sizeof(WCHAR);
        CHECK(bytes >= FIELD_OFFSET(FILE_NOTIFY_INFORMATION, FileName) + size);
        CHECK(bytes <= sizeof(r->notice) && !n->NextEntryOffset);
        CHECK(n->Action == FILE_ACTION_ADDED && n->FileNameLength == size);
        CHECK(!memcmp(n->FileName, name, size));
    } else {
        CHECK(bytes == (status == ERROR_SUCCESS ? r->expected_bytes : 0u));
    }
    return expected;
}

static void try_release(void)
{
    if (released || requests[1].pending || requests[2].pending) return;
    CHECK(UnlockFileEx(blocker, 0, 1, 0, &held));
    released = 1;
    record("unlocked", 0, 0, 0);
}

static void cancel(DWORD key)
{
    Request *r = &requests[key];
    CHECK(r->pending && CancelIoEx(r->file, &r->ov));
    record("cancel", key, 0, 0);
    try_release();
    terminal(key, ERROR_OPERATION_ABORTED);
}

static void complete_change(void)
{
    Request *r = &requests[2];
    marker = CreateFileW(L"change\\done", FILE_READ_ATTRIBUTES | DELETE, Share, NULL,
        CREATE_NEW, FILE_ATTRIBUTE_TEMPORARY | FILE_FLAG_DELETE_ON_CLOSE, NULL);
    CHECK(marker != INVALID_HANDLE_VALUE);
    CHECK(WaitForSingleObject(r->ov.hEvent, LimitMs) == WAIT_OBJECT_0);
    record("signaled", 2, 0, 0);
    BOOL ok = CancelIoEx(r->file, &r->ov);
    DWORD err = ok ? 0 : GetLastError();
    record("late_cancel", 2, err, 0);
    CHECK(ok || err == ERROR_NOT_FOUND);
    try_release();
    terminal(2, ERROR_SUCCESS);
}

static void try_query(void)
{
    if (!released || cancelled || requests[3].pending || queried) return;
    FILE_STANDARD_INFO info;
    CHECK(GetFileInformationByHandleEx(blocker, FileStandardInfo, &info, sizeof(info)));
    CHECK(!info.Directory && info.EndOfFile.QuadPart == 0);
    queried = 1;
    record("query", 0, 0, 0);
}

/* A pending lock beyond the data and an unresolved read result are separate
 * owners. IOCP retirement is observed here, not a physical DMA boundary. */
enum { Block = 4096 };
static BYTE sample[Block], result[Block];
static int stopped, resolved, written, committed, withdrawn;

static void try_write(void)
{
    if (!stopped || written || withdrawn || requests[1].pending || requests[3].pending || !resolved) return;
    BYTE data[Block];
    memset(data, 0x42, sizeof(data));
    DWORD n;
    written = 1;
    CHECK(SetFilePointer(blocker, 0, NULL, FILE_BEGIN) == 0);
    CHECK(WriteFile(blocker, data, Block, &n, NULL) && n == Block);
    record("write", 0, 0, n);
}

static void resolve_read(BYTE *bytes, DWORD size)
{
    CHECK(!resolved && !requests[1].pending);
    CHECK(size == requests[1].expected_bytes);
    for (DWORD i = 0; i < size; i++) CHECK(bytes[i] == 0x41);
    committed = !stopped;
    if (committed) memcpy(result, bytes, Block);
    memset(bytes, 0, size);
    resolved = 1;
    record(committed ? "commit" : "discard", 1, 0, size);
}

static void start_read_and_lock(void)
{
    bind_request(1, ReOpenFile(blocker, GENERIC_READ, Share, FILE_FLAG_OVERLAPPED));
    held.Offset = Block;
    requests[3].ov.Offset = Block;
    CHECK(LockFileEx(blocker, LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY, 0, 1, 0, &held));
    CHECK(!LockFileEx(requests[3].file, LOCKFILE_EXCLUSIVE_LOCK, 0, 1, 0, &requests[3].ov)
          && GetLastError() == ERROR_IO_PENDING);
    requests[3].pending = TRUE;
    record("waiting", 3, ERROR_IO_PENDING, 0);

    Request *r = &requests[1];
    r->expected_bytes = Block;
    BOOL ok = ReadFile(r->file, sample, Block, NULL, &r->ov);
    DWORD err = ok ? 0 : GetLastError();
    CHECK(ok || err == ERROR_IO_PENDING);
    r->pending = TRUE;
    record("read", 1, err, Block);
    CHECK(WaitForSingleObject(r->ov.hEvent, LimitMs) == WAIT_OBJECT_0);
    record("signaled", 1, 0, 0);
}

static void result_case(int early, int discard_first)
{
    DWORD n;
    BYTE data[Block];
    memset(data, 0x41, Block);
    CHECK(WriteFile(blocker, data, Block, &n, NULL) && n == Block);
    start_read_and_lock();
    if (early) {
        terminal(1, 0);
        resolve_read(sample, Block);
    }
    stopped = 1;
    record("stop", 0, 0, 0);
    try_write();
    if (!early) terminal(1, 0);
    if (discard_first) resolve_read(sample, Block);
    try_write();
    CHECK(WaitForSingleObject(requests[3].ov.hEvent, 0) == WAIT_TIMEOUT);
    CHECK(CancelIoEx(requests[3].file, &requests[3].ov));
    record("cancel", 3, 0, 0);
    try_write();
    terminal(3, ERROR_OPERATION_ABORTED);
    try_write();
    if (!resolved) resolve_read(sample, Block);
    try_write();
    CHECK(written && committed == early);
    CHECK(SetFilePointer(blocker, 0, NULL, FILE_BEGIN) == 0);
    CHECK(ReadFile(blocker, data, Block, &n, NULL) && n == Block);
    for (int i = 0; i < Block; i++) CHECK(data[i] == 0x42);
    record("readback", 0, 0, n);
    if (!committed) memcpy(result, data, Block);
    for (int i = 0; i < Block; i++) CHECK(result[i] == (early ? 0x41 : 0x42));
    record(committed ? "snapshot" : "fallback", 0, 0, Block);
    expect_empty();
    CHECK(UnlockFileEx(blocker, 0, 1, 0, &held));
    for (int i = 1; i <= 3; i += 2)
        CHECK(!requests[i].pending && CloseHandle(requests[i].file) && CloseHandle(requests[i].ov.hEvent));
    CHECK(CloseHandle(blocker) && CloseHandle(port));
    record("closed", 0, 0, 0);
}

static void check_waiting_lock(void)
{
    Request *r = &requests[3];
    DWORD bytes;
    CHECK(r->pending && !GetOverlappedResult(r->file, &r->ov, &bytes, FALSE));
    DWORD err = GetLastError();
    CHECK(err == ERROR_IO_INCOMPLETE);
    record("probe", 3, err, 0);
}

static void check_rw_open(int allowed)
{
    HANDLE rw = ReOpenFile(blocker, GENERIC_READ | GENERIC_WRITE, Share, 0);
    if (allowed) {
        CHECK(rw != INVALID_HANDLE_VALUE);
        record("rw_open", 2, 0, 0);
        CHECK(CloseHandle(rw));
    } else {
        DWORD err = GetLastError();
        CHECK(rw == INVALID_HANDLE_VALUE && err == ERROR_SHARING_VIOLATION);
        record("conflict", 2, err, 0);
    }
}

static void release_and_reopen(HANDLE guard)
{
    CHECK(CloseHandle(guard));
    record("release", 2, 0, 0);
    check_rw_open(1);
}

static HANDLE seed_and_guard(const BYTE *data, DWORD length)
{
    DWORD n;
    HANDLE seed = ReOpenFile(blocker, GENERIC_WRITE, Share, 0);
    CHECK(seed != INVALID_HANDLE_VALUE);
    CHECK(WriteFile(seed, data, length, &n, NULL) && n == length);
    CHECK(FlushFileBuffers(seed) && CloseHandle(seed));
    record("initial", 0, 0, n);
    HANDLE guard = ReOpenFile(blocker, GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_DELETE, 0);
    CHECK(guard != INVALID_HANDLE_VALUE);
    record("guard", 2, 0, 0);
    return guard;
}

/* The guard belongs to a different opening. Its release need not wait for
 * either the private READ result or the lock beyond EOF. Request RW access
 * but never write through the admitted handle. */
static int share_release(int early)
{
    DWORD n;
    BYTE original[Block];
    memset(original, 0x41, Block);
    memset(result, 0xcc, Block);
    HANDLE guard = seed_and_guard(original, Block);
    bind_request(3, ReOpenFile(blocker, GENERIC_READ, Share, FILE_FLAG_OVERLAPPED));
    start_read_and_lock();
    stopped = 1;
    record("stop", 0, 0, 0);
    terminal(1, ERROR_SUCCESS);
    CHECK(!resolved && !committed && !memcmp(sample, original, Block));
    check_rw_open(0);
    check_waiting_lock();
    if (early) {
        release_and_reopen(guard);
        check_waiting_lock();
    }
    CHECK(CancelIoEx(requests[3].file, &requests[3].ov));
    record("cancel", 3, 0, 0);
    terminal(3, ERROR_OPERATION_ABORTED);
    if (!early) check_rw_open(0);
    resolve_read(sample, Block);
    CHECK(resolved && !committed && !written);
    for (DWORD i = 0; i < Block; ++i) CHECK(!sample[i] && result[i] == 0xcc);
    record("withheld", 1, 0, Block);
    CHECK(UnlockFileEx(blocker, 0, 1, 0, &held));
    record("unlocked", 0, 0, 0);
    if (!early) release_and_reopen(guard);
    LARGE_INTEGER length;
    CHECK(GetFileSizeEx(blocker, &length) && length.QuadPart == Block);
    CHECK(SetFilePointer(blocker, 0, NULL, FILE_BEGIN) == 0);
    CHECK(ReadFile(blocker, sample, Block, &n, NULL) && n == Block);
    CHECK(!memcmp(sample, original, Block));
    record("unchanged", 0, 0, n);
    expect_empty();
    for (int i = 1; i <= 3; i += 2)
        CHECK(!requests[i].pending && CloseHandle(requests[i].file) && CloseHandle(requests[i].ov.hEvent));
    CHECK(CloseHandle(blocker) && CloseHandle(port));
    record("closed", 0, 0, 0);
    return 0;
}

static DWORD probe_read(Request *r, BOOL was_pending)
{
    DWORD n;
    BOOL done = GetOverlappedResult(r->file, &r->ov, &n, FALSE);
    DWORD err = done ? 0 : GetLastError();
    CHECK(done ? n == r->expected_bytes : (was_pending && err == ERROR_IO_INCOMPLETE));
    return err;
}

/* Same volume in both cases. Only the second case reads a distinct file. */
static void check_read_identity(HANDLE reader, int separate)
{
    FILE_ID_INFO a, b;
    CHECK(GetFileInformationByHandleEx(blocker, FileIdInfo, &a, sizeof(a)));
    CHECK(GetFileInformationByHandleEx(reader, FileIdInfo, &b, sizeof(b)));
    CHECK(a.VolumeSerialNumber == b.VolumeSerialNumber);
    CHECK((memcmp(&a.FileId, &b.FileId, sizeof(a.FileId)) != 0) == separate);
}

/* Probe the actual READ after closing the result gate. Do not log or
 * explicitly wait between submission and the last nonblocking check.
 * Open and close can themselves take time. */
static int inflight_case(int revoke_first, int share_read, int separate)
{
    enum { Size = 1 << 20 };
    BYTE *data = VirtualAlloc(NULL, Size, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
    CHECK(data && ((ULONG_PTR)data % Block) == 0);
    DWORD n;
    memset(data, 0x41, Size);
    HANDLE guard = NULL, rw = NULL, source = blocker;
    if (share_read) {
        guard = seed_and_guard(data, Size);
        memset(result, 0xcc, Block);
        check_rw_open(0);
        if (separate) {
            source = CreateFileW(L"source.tmp", GENERIC_READ | GENERIC_WRITE | DELETE, Share,
                NULL, CREATE_NEW, FILE_ATTRIBUTE_TEMPORARY | FILE_FLAG_DELETE_ON_CLOSE, NULL);
            CHECK(source != INVALID_HANDLE_VALUE);
            CHECK(WriteFile(source, data, Size, &n, NULL) && n == Size);
            CHECK(FlushFileBuffers(source));
        }
    } else {
        CHECK(WriteFile(blocker, data, Size, &n, NULL) && n == Size);
        CHECK(FlushFileBuffers(blocker));
    }
    memset(data, 0, Size);
    bind_request(1, ReOpenFile(source, GENERIC_READ, Share,
                               FILE_FLAG_OVERLAPPED | FILE_FLAG_NO_BUFFERING));
    Request *r = &requests[1];
    r->expected_bytes = Size;
    if (share_read) {
        check_read_identity(r->file, separate);
        record(separate ? "separate" : "same", 1, 0, Size);
    }
    BOOL ok = ReadFile(r->file, data, Size, NULL, &r->ov);
    DWORD submit = ok ? 0 : GetLastError();
    CHECK(ok || submit == ERROR_IO_PENDING);
    r->pending = TRUE;
    stopped = 1;
    /* Seal the caller decision only. The READ still owns data and ov. */
    if (revoke_first) resolved = 1;
    try_write();
    CHECK(!written);
    DWORD before = 0, after = 0;
    BOOL pending = submit == ERROR_IO_PENDING;
    if (share_read) {
        before = probe_read(r, pending);
        CHECK(CloseHandle(guard));
        after = probe_read(r, before == ERROR_IO_INCOMPLETE);
        pending = after == ERROR_IO_INCOMPLETE;
        rw = ReOpenFile(blocker, GENERIC_READ | GENERIC_WRITE, Share, 0);
        CHECK(rw != INVALID_HANDLE_VALUE);
    }
    DWORD probe = probe_read(r, pending);
    /* Transcript timestamps here are emission times. The probe status is the proof. */
    record("read", 1, submit, Size);
    record("stop", 0, 0, 0);
    if (revoke_first) record("revoke", 1, 0, 0);
    if (share_read) {
        record("before_release", 1, before, 0);
        record("release", 2, 0, 0);
        record("after_release", 1, after, 0);
        record("rw_open", 2, 0, 0);
    }
    record("probe", 1, probe, 0);
    terminal(1, ERROR_SUCCESS);
    if (revoke_first) {
        CHECK(resolved && !r->pending && !committed);
        for (DWORD i = 0; i < Size; ++i) CHECK(data[i] == 0x41);
        memset(data, 0, Size);
        record("discard", 1, 0, Size);
    } else {
        try_write();
        CHECK(!written);
        resolve_read(data, Size);
    }
    CHECK(!committed && resolved);
    if (share_read) {
        CHECK(!written && CloseHandle(rw));
        if (separate) CHECK(CloseHandle(source));
        for (DWORD i = 0; i < Size; ++i) CHECK(!data[i]);
        for (DWORD i = 0; i < Block; ++i) CHECK(result[i] == 0xcc);
        record("withheld", 1, 0, Block);
    }
    CHECK(VirtualFree(data, 0, MEM_RELEASE));
    if (!share_read && probe == ERROR_IO_INCOMPLETE) {
        try_write();
        try_write();
        CHECK(written);
        CHECK(SetFilePointer(blocker, 0, NULL, FILE_BEGIN) == 0);
        CHECK(ReadFile(blocker, result, Block, &n, NULL) && n == Block);
        for (int i = 0; i < Block; ++i) CHECK(result[i] == 0x42);
        record("fallback", 0, 0, n);
    }
    expect_empty();
    CHECK(CloseHandle(r->file) && CloseHandle(r->ov.hEvent));
    CHECK(CloseHandle(blocker) && CloseHandle(port));
    record("closed", 0, 0, 0);
    return 0;
}

/* Two overlapping reads share the write gate but never the destination.
 * Accept either IOCP order. Only inspect storage after its own terminal. */
static int two_reads(int cancel_tail, int expire)
{
    enum { Size = 1 << 20 };
    BYTE *storage = VirtualAlloc(NULL, Size + Block, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
    CHECK(storage && ((ULONG_PTR)storage % Block) == 0);
    DWORD n, submit[4] = {0};
    memset(storage, 0x41, Size);
    CHECK(WriteFile(blocker, storage, Size, &n, NULL) && n == Size);
    CHECK(FlushFileBuffers(blocker));
    memset(storage, 0, Size + Block);
    memset(result, 0xcc, Block);
    for (DWORD k = 1; k <= 3; k += 2) {
        bind_request(k, ReOpenFile(blocker, GENERIC_READ, Share,
                                   FILE_FLAG_OVERLAPPED | FILE_FLAG_NO_BUFFERING));
        requests[k].expected_bytes = k == 1 ? Block : Size;
    }
    for (DWORD k = 1; k <= 3; k += 2) {
        Request *r = &requests[k];
        BOOL ok = ReadFile(r->file, k == 1 ? storage : storage + Block, r->expected_bytes, NULL, &r->ov);
        submit[k] = ok ? 0 : GetLastError();
        CHECK(ok || submit[k] == ERROR_IO_PENDING);
        r->pending = TRUE;
    }
    stopped = resolved = 1; /* Revoke both deliveries before either dequeue. */
    try_write();
    CHECK(!written);
    DWORD first = terminal(0, ERROR_SUCCESS);
    DWORD last = 4 - first;
    try_write();
    CHECK(!written);
    Request *tail = &requests[last];
    BOOL done = GetOverlappedResult(tail->file, &tail->ov, &n, FALSE);
    DWORD probe = done ? 0 : GetLastError();
    CHECK(done ? n == tail->expected_bytes : (probe == ERROR_IO_INCOMPLETE && submit[last] == ERROR_IO_PENDING));
    DWORD cancel_error = 0;
    DWORD wait = WAIT_OBJECT_0;
    if (expire && !done) {
        wait = WaitForSingleObject(tail->ov.hEvent, 0);
        CHECK(wait == WAIT_OBJECT_0 || wait == WAIT_TIMEOUT);
        if (wait == WAIT_TIMEOUT) {
            withdrawn = 1;
            try_write();
            CHECK(tail->pending && !written);
        }
    }
    if (cancel_tail && !done) {
        tail->cancel_accepted = CancelIoEx(tail->file, &tail->ov);
        cancel_error = tail->cancel_accepted ? 0 : GetLastError();
        try_write();
        CHECK(!written && tail->pending);
    }
    /* Emit after the probe and optional cancellation to avoid stdout delays. */
    for (DWORD k = 1; k <= 3; k += 2) record("read", k, submit[k], requests[k].expected_bytes);
    record("stop", 0, 0, 0);
    record("terminal", first, 0, requests[first].expected_bytes);
    record("probe", last, probe, 0);
    if (expire && !done) {
        record("wait", last, wait, 0);
        if (withdrawn) record("withdraw", 0, 0, 0);
    }
    if (cancel_tail && !done) {
        record("cancel_read", last, cancel_error, 0);
        CHECK(tail->cancel_accepted || cancel_error == ERROR_NOT_FOUND);
        record("held", last, 0, 0);
    }
    for (DWORD i = 0; i < 2; ++i) {
        DWORD k = i ? last : first;
        if (i) terminal(last, ERROR_SUCCESS);
        Request *r = &requests[k];
        BYTE *bytes = k == 1 ? storage : storage + Block;
        for (DWORD j = 0; j < Block; ++j) CHECK(result[j] == 0xcc);
        if (r->aborted) {
            /* A cancelled READ supplies no usable bytes. */
            record("aborted", k, ERROR_OPERATION_ABORTED, 0);
        } else {
            for (DWORD j = 0; j < r->expected_bytes; ++j) CHECK(bytes[j] == 0x41);
            record("private", k, 0, r->expected_bytes);
        }
        CHECK(CloseHandle(r->file) && CloseHandle(r->ov.hEvent));
    }
    if (expire) {
        /* Even after the final dequeue a withdrawn write must stay withdrawn. */
        if (withdrawn) try_write();
        CHECK(!written && SetFilePointer(blocker, 0, NULL, FILE_BEGIN) == 0);
        memset(storage, 0, Size);
        CHECK(ReadFile(blocker, storage, Size, &n, NULL) && n == Size);
        for (DWORD j = 0; j < Size; ++j) CHECK(storage[j] == 0x41);
        record("unchanged", 0, 0, n);
    }
    CHECK(VirtualFree(storage, 0, MEM_RELEASE));
    if (!expire && !done) {
        try_write();
        CHECK(written && SetFilePointer(blocker, 0, NULL, FILE_BEGIN) == 0);
        CHECK(ReadFile(blocker, result, Block, &n, NULL) && n == Block);
        for (DWORD j = 0; j < Block; ++j) CHECK(result[j] == 0x42);
        record("fallback", 0, 0, n);
    }
    expect_empty();
    CHECK(CloseHandle(blocker) && CloseHandle(port));
    record("closed", 0, 0, 0);
    return 0;
}

/* The dependent flush is requested by the harness, not submitted to NTFS
 * until both prior operations are resolved. All state belongs to one thread. */
enum Change { HeldChange, AppliedChange, WithdrawnChange };
typedef struct {
    enum Change change;
    BOOL flushed;
} OrderedFlush;

static void try_flush(OrderedFlush *order)
{
    if (order->flushed || order->change == HeldChange || requests[1].pending) return;
    CHECK(FlushFileBuffers(blocker));
    order->flushed = TRUE;
    record("flush", 3, 0, 0);
}

#include "flush_claim.h"

static DWORD WINAPI apply_change(void *context)
{
    FlushRace *race = context;
    DWORD n;
    if (!WriteFile(race->file, race->change, Block, &n, NULL) || n != Block) return stop_flush(race, 5);
    return publish_and_claim(race, &race->writer, 2);
}

static void race_flush(DWORD offset)
{
    /* Keep state alive even on the process-exit path. The helper never
     * inspects the OVERLAPPED or the bulk buffer owned by the caller. */
    static FlushRace race;
    DWORD code;
    race.file = blocker;
    CHECK(SetFilePointer(blocker, (LONG)offset, NULL, FILE_BEGIN) == offset);
    memset(race.change, 0x43, Block);
    race.ready = CreateEventW(NULL, TRUE, FALSE, NULL);
    CHECK(race.ready);
    HANDLE worker = CreateThread(NULL, 0, apply_change, &race, 0, NULL);
    CHECK(worker);
    terminal(1, ERROR_SUCCESS);
    DWORD rc = publish_and_claim(&race, &race.prior, 1);
    CHECK(WaitForSingleObject(worker, LimitMs) == WAIT_OBJECT_0);
    CHECK(GetExitCodeThread(worker, &code) && !code && !rc);
    CHECK(CloseHandle(worker) && CloseHandle(race.ready));
    CHECK(race.bits == 7 && race.prior.issued != race.writer.issued);
    /* Emit by role after joining. The atomic return values carry the order. */
    record("apply", 2, 0, Block);
    record("arrive", 1, 0, (DWORD)race.prior.after_publish);
    record("arrive", 2, 0, (DWORD)race.writer.after_publish);
    record("claim", 1, 0, (DWORD)race.prior.before_claim);
    record("claim", 2, 0, (DWORD)race.writer.before_claim);
    record("flush", race.prior.issued ? 1 : 2, 0, 0);
}

static int ordered_flush(int withdraw, int race)
{
    enum { Bulk = 1 << 20, Total = Bulk + 2 * Block };
    BYTE *data = VirtualAlloc(NULL, Total, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
    CHECK(data && ((ULONG_PTR)data % Block) == 0);
    DWORD n;
    memset(data, 0x41, Total);
    CHECK(WriteFile(blocker, data, Total, &n, NULL) && n == Total);
    CHECK(FlushFileBuffers(blocker));
    bind_request(1, ReOpenFile(blocker, GENERIC_WRITE, Share,
                               FILE_FLAG_OVERLAPPED | FILE_FLAG_NO_BUFFERING));
    Request *prior = &requests[1];
    prior->expected_bytes = Bulk;
    memset(data, 0x42, Bulk);
    BOOL ok = WriteFile(prior->file, data, Bulk, NULL, &prior->ov);
    DWORD submit = ok ? 0 : GetLastError();
    CHECK(ok || submit == ERROR_IO_PENDING);
    prior->pending = TRUE;
    OrderedFlush order = {HeldChange, FALSE};
    try_flush(&order);
    CHECK(!order.flushed);
    BOOL done = GetOverlappedResult(prior->file, &prior->ov, &n, FALSE);
    DWORD probe = done ? 0 : GetLastError();
    CHECK(done ? n == Bulk : (probe == ERROR_IO_INCOMPLETE && submit == ERROR_IO_PENDING));
    /* No logging between submission and the nonwaiting sample. */
    record("writer", 1, submit, Bulk);
    record("hold", 2, 0, Block);
    record("flush_request", 3, 0, 0);
    record("probe", 1, probe, 0);
    if (!done && withdraw) {
        order.change = WithdrawnChange;
        record("withdraw", 2, 0, 0);
        try_flush(&order);
        CHECK(!order.flushed);
    }
    if (race && !done) race_flush(Bulk);
    else terminal(1, ERROR_SUCCESS);
    if (!done && !race) {
        try_flush(&order);
        if (!withdraw) {
            CHECK(!order.flushed && order.change == HeldChange);
            CHECK(SetFilePointer(blocker, Bulk, NULL, FILE_BEGIN) == Bulk);
            memset(data, 0x43, Block);
            CHECK(WriteFile(blocker, data, Block, &n, NULL) && n == Block);
            order.change = AppliedChange;
            record("apply", 2, 0, n);
        }
        try_flush(&order);
        try_flush(&order);
        CHECK(order.flushed);
    }
    if (!done) {
        HANDLE verify = ReOpenFile(blocker, GENERIC_READ, Share, FILE_FLAG_NO_BUFFERING);
        CHECK(verify != INVALID_HANDLE_VALUE);
        memset(data, 0, Total);
        CHECK(ReadFile(verify, data, Total, &n, NULL) && n == Total);
        CHECK(CloseHandle(verify));
        for (DWORD i = 0; i < Bulk; ++i) CHECK(data[i] == 0x42);
        record("check_prior", 1, 0, Bulk);
        for (DWORD i = Bulk + Block; i < Total; ++i) CHECK(data[i] == 0x41);
        record("check_guard", 0, 0, Block);
        for (DWORD i = Bulk; i < Bulk + Block; ++i) CHECK(data[i] == (withdraw ? 0x41 : 0x43));
        record(withdraw ? "unchanged" : "changed", 2, 0, Block);
    }
    expect_empty();
    CHECK(VirtualFree(data, 0, MEM_RELEASE));
    CHECK(CloseHandle(prior->file) && CloseHandle(prior->ov.hEvent));
    CHECK(CloseHandle(blocker) && CloseHandle(port));
    record("closed", 0, 0, 0);
    return 0;
}

/* Compare the same bytes through a surviving shared view and an independent
 * file opening. No volume lock, device I/O or durable-write claim. */
static void expect_blocked_read(HANDLE reader)
{
    LARGE_INTEGER middle = {0};
    middle.QuadPart = Block;
    CHECK(SetFilePointerEx(reader, middle, NULL, FILE_BEGIN));
    DWORD n = 0;
    BOOL ok = ReadFile(reader, sample, Block, &n, NULL);
    DWORD error = ok ? 0 : GetLastError();
    record("blocked", 3, error, n);
    CHECK(!ok && error == ERROR_LOCK_VIOLATION && !n);
}

static int mapped_lock(void)
{
    enum { Size = 3 * Block };
    static BYTE expected[Size], actual[Size];
    memset(expected, 0x51, Block);
    memset(expected + Block, 0x41, Block);
    memset(expected + 2 * Block, 0x61, Block);
    HANDLE writer = ReOpenFile(blocker, GENERIC_READ | GENERIC_WRITE, Share, 0);
    CHECK(writer != INVALID_HANDLE_VALUE);
    DWORD n;
    CHECK(WriteFile(writer, expected, Size, &n, NULL) && n == Size && FlushFileBuffers(writer));
    record("initial", 1, 0, n);
    HANDLE mapping = CreateFileMappingW(writer, NULL, PAGE_READWRITE, 0, 0, NULL);
    CHECK(mapping);
    BYTE *view = MapViewOfFile(mapping, FILE_MAP_WRITE, 0, 0, Size);
    CHECK(view && !memcmp(view, expected, Size));
    CHECK(CloseHandle(mapping) && CloseHandle(writer));
    record("view_only", 1, 0, Size);
    HANDLE reader = ReOpenFile(blocker, GENERIC_READ, Share, 0);
    CHECK(reader != INVALID_HANDLE_VALUE);
    DWORD restrictive = FILE_SHARE_READ | FILE_SHARE_DELETE;
    HANDLE denied = ReOpenFile(blocker, GENERIC_READ, restrictive, 0);
    DWORD error = denied == INVALID_HANDLE_VALUE ? GetLastError() : 0;
    record("share_conflict", 2, error, 0);
    CHECK(denied == INVALID_HANDLE_VALUE && error == ERROR_SHARING_VIOLATION);
    held.Offset = Block;
    CHECK(LockFileEx(blocker, LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY,
                     0, Block, 0, &held));
    record("locked", 2, 0, Block);
    expect_blocked_read(reader);
    memset(view + Block, 0x42, Block);
    record("mapped_change", 1, 0, Block);
    /* Read through the lock owner's separate opening while the view
     * is live, before even requesting writeback of the dirty page. */
    LARGE_INTEGER zero = {0}, length;
    CHECK(SetFilePointerEx(blocker, zero, NULL, FILE_BEGIN));
    CHECK(ReadFile(blocker, actual, Size, &n, NULL) && n == Size);
    memset(expected + Block, 0x42, Block);
    CHECK(!memcmp(actual, expected, Size));
    record("owner_read", 2, 0, n);
    CHECK(FlushViewOfFile(view + Block, Block));
    record("view_flush", 1, 0, Block);
    expect_blocked_read(reader);
    CHECK(UnmapViewOfFile(view));
    record("unmapped", 1, 0, 0);
    HANDLE after = ReOpenFile(blocker, GENERIC_READ, restrictive, 0);
    CHECK(after != INVALID_HANDLE_VALUE);
    record("share_open", 2, 0, 0);
    CHECK(UnlockFileEx(blocker, 0, Block, 0, &held));
    record("unlocked", 2, 0, Block);
    CHECK(GetFileSizeEx(reader, &length) && length.QuadPart == Size);
    CHECK(SetFilePointerEx(reader, zero, NULL, FILE_BEGIN));
    memset(actual, 0, Size);
    CHECK(ReadFile(reader, actual, Size, &n, NULL) && n == Size);
    CHECK(!memcmp(actual, expected, Size));
    record("verified", 3, 0, n);
    CHECK(CloseHandle(after) && CloseHandle(reader) && CloseHandle(blocker) && CloseHandle(port));
    record("closed", 0, 0, 0);
    return 0;
}

int main(int argc, char **argv)
{
    CHECK(argc == 2);
    cancelled = !strcmp(argv[1], "cancel");
    int reverse = !strcmp(argv[1], "reverse");
    int early = !strcmp(argv[1], "committed");
    int discard_first = !strcmp(argv[1], "drop-first");
    int drain = early || discard_first || !strcmp(argv[1], "drain-first");
    int revoke_first = !strcmp(argv[1], "revoke-first");
    int separate = !strcmp(argv[1], "share-separate");
    int share_read = separate || !strcmp(argv[1], "share-read");
    int inflight = share_read || revoke_first || !strcmp(argv[1], "inflight");
    int cancel_tail = !strcmp(argv[1], "two-cancel");
    int expire = !strcmp(argv[1], "two-expire");
    int two = cancel_tail || expire || !strcmp(argv[1], "two");
    int withdraw = !strcmp(argv[1], "flush-withdraw");
    int race = !strcmp(argv[1], "flush-race");
    int ordered = withdraw || race || !strcmp(argv[1], "flush-order");
    int mapped = !strcmp(argv[1], "mapped-lock");
    int drop_share = !strcmp(argv[1], "share-early");
    int sharing = drop_share || !strcmp(argv[1], "share-drained");
    CHECK(sharing || mapped || ordered || two || inflight || drain || reverse || cancelled || !strcmp(argv[1], "forward"));
    LARGE_INTEGER freq;
    CHECK(QueryPerformanceFrequency(&freq) && freq.QuadPart > 0 && freq.QuadPart <= MAXDWORD);
    record("clock", 0, 0, (DWORD)freq.QuadPart);
    WCHAR root[MAX_PATH], cwd[MAX_PATH], fs[32];
    DWORD length = GetCurrentDirectoryW(MAX_PATH, cwd);
    CHECK(length && length < MAX_PATH && GetVolumePathNameW(cwd, root, MAX_PATH));
    CHECK(GetDriveTypeW(root) == DRIVE_FIXED);
    CHECK(GetVolumeInformationW(root, NULL, 0, NULL, NULL, NULL, fs, 32) && !_wcsicmp(fs, L"NTFS"));
    port = CreateIoCompletionPort(INVALID_HANDLE_VALUE, NULL, 0, 1);
    CHECK(port);
    DWORD access = GENERIC_READ | DELETE;
    if (!mapped && !sharing && !share_read) access |= GENERIC_WRITE;
    blocker = CreateFileW(L"hold.tmp", access, Share, NULL,
        CREATE_NEW, FILE_ATTRIBUTE_TEMPORARY | FILE_FLAG_DELETE_ON_CLOSE, NULL);
    CHECK(blocker != INVALID_HANDLE_VALUE);
    if (sharing) return share_release(drop_share);
    if (mapped) return mapped_lock();
    if (ordered) return ordered_flush(withdraw, race);
    if (two) return two_reads(cancel_tail, expire);
    if (inflight) return inflight_case(revoke_first, share_read, separate);
    bind_request(3, ReOpenFile(blocker, GENERIC_READ | GENERIC_WRITE, Share, FILE_FLAG_OVERLAPPED));
    if (drain) {
        result_case(early, discard_first);
        return 0;
    }
    CHECK(LockFileEx(blocker, LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY, 0, 1, 0, &held));
    record("held", 0, 0, 0);
    watch(1, L"cancelled");
    watch(2, L"change");
    Request *r = &requests[3];
    BOOL ok = LockFileEx(r->file, LOCKFILE_EXCLUSIVE_LOCK, 0, 1, 0, &r->ov);
    DWORD err = ok ? 0 : GetLastError();
    CHECK(!ok && err == ERROR_IO_PENDING);
    r->pending = TRUE;
    record("waiting", 3, err, 0);
    for (int i = 1; i <= 3; ++i)
        CHECK(WaitForSingleObject(requests[i].ov.hEvent, 0) == WAIT_TIMEOUT);
    expect_empty();
    if (cancelled) cancel(3);
    for (int i = 0; i < 2; ++i) {
        if (i == reverse) cancel(1);
        else complete_change();
        expect_empty();
        try_release();
        try_query();
    }
    try_release();
    CHECK(released);
    if (!cancelled) terminal(3, 0);
    try_query();
    try_query();
    CHECK(queried == !cancelled);
    /* A second open must independently see the grant or its absence. */
    OVERLAPPED check = {0};
    ok = LockFileEx(blocker, LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY,
                    0, 1, 0, &check);
    err = ok ? 0 : GetLastError();
    record("verify", 0, err, 0);
    if (cancelled) {
        CHECK(ok && UnlockFileEx(blocker, 0, 1, 0, &check));
    } else {
        CHECK(!ok && err == ERROR_LOCK_VIOLATION);
    }
    expect_empty();
    for (int i = 1; i <= 3; ++i) {
        Request *item = &requests[i];
        CHECK(!item->pending && CloseHandle(item->file) && CloseHandle(item->ov.hEvent));
    }
    CHECK(CloseHandle(marker) && CloseHandle(blocker) && CloseHandle(port));
    CHECK(RemoveDirectoryW(L"cancelled") && RemoveDirectoryW(L"change"));
    record("closed", 0, 0, 0);
    return 0;
}
