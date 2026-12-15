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
    DWORD read_size;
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
        CHECK(bytes == (status == ERROR_SUCCESS ? r->read_size : 0u));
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
static int stopped, resolved, written, committed;

static void try_write(void)
{
    if (!stopped || written || requests[1].pending || requests[3].pending || !resolved) return;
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
    CHECK(size == requests[1].read_size);
    for (DWORD i = 0; i < size; i++) CHECK(bytes[i] == 0x41);
    committed = !stopped;
    if (committed) memcpy(result, bytes, Block);
    memset(bytes, 0, size);
    resolved = 1;
    record(committed ? "commit" : "discard", 1, 0, size);
}

static void result_case(int early, int discard_first)
{
    DWORD n;
    BYTE data[Block];
    memset(data, 0x41, Block);
    CHECK(WriteFile(blocker, data, Block, &n, NULL) && n == Block);
    bind_request(1, ReOpenFile(blocker, GENERIC_READ, Share, FILE_FLAG_OVERLAPPED));
    held.Offset = Block;
    requests[3].ov.Offset = Block;
    CHECK(LockFileEx(blocker, LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY, 0, 1, 0, &held));
    CHECK(!LockFileEx(requests[3].file, LOCKFILE_EXCLUSIVE_LOCK, 0, 1, 0, &requests[3].ov)
          && GetLastError() == ERROR_IO_PENDING);
    requests[3].pending = TRUE;
    record("waiting", 3, ERROR_IO_PENDING, 0);

    Request *r = &requests[1];
    r->read_size = Block;
    BOOL ok = ReadFile(r->file, sample, Block, NULL, &r->ov);
    DWORD err = ok ? 0 : GetLastError();
    CHECK(ok || err == ERROR_IO_PENDING);
    r->pending = TRUE;
    record("read", 1, err, Block);
    CHECK(WaitForSingleObject(r->ov.hEvent, LimitMs) == WAIT_OBJECT_0);
    record("signaled", 1, 0, 0);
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

/* Probe the actual READ after closing the result gate. Do not log or wait
 * between submission and the probe. An already completed READ is inconclusive. */
static int inflight_case(int revoke_first)
{
    enum { Size = 1 << 20 };
    BYTE *data = VirtualAlloc(NULL, Size, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
    CHECK(data && ((ULONG_PTR)data % Block) == 0);
    DWORD n;
    memset(data, 0x41, Size);
    CHECK(WriteFile(blocker, data, Size, &n, NULL) && n == Size);
    CHECK(FlushFileBuffers(blocker));
    memset(data, 0, Size);
    bind_request(1, ReOpenFile(blocker, GENERIC_READ, Share,
                               FILE_FLAG_OVERLAPPED | FILE_FLAG_NO_BUFFERING));
    Request *r = &requests[1];
    r->read_size = Size;
    BOOL ok = ReadFile(r->file, data, Size, NULL, &r->ov);
    DWORD submit = ok ? 0 : GetLastError();
    CHECK(ok || submit == ERROR_IO_PENDING);
    r->pending = TRUE;
    stopped = 1;
    /* Seal the caller decision only. The READ still owns data and ov. */
    if (revoke_first) resolved = 1;
    try_write();
    CHECK(!written);
    DWORD done = 0;
    BOOL complete = GetOverlappedResult(r->file, &r->ov, &done, FALSE);
    DWORD probe = complete ? 0 : GetLastError();
    CHECK(complete ? done == Size : (probe == ERROR_IO_INCOMPLETE && submit == ERROR_IO_PENDING));
    /* Transcript timestamps here are emission times. The probe status is the proof. */
    record("read", 1, submit, Size);
    record("stop", 0, 0, 0);
    if (revoke_first) record("revoke", 1, 0, 0);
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
    CHECK(VirtualFree(data, 0, MEM_RELEASE));
    if (!complete) {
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
static int two_reads(void)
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
        requests[k].read_size = k == 1 ? Block : Size;
    }
    for (DWORD k = 1; k <= 3; k += 2) {
        Request *r = &requests[k];
        BOOL ok = ReadFile(r->file, k == 1 ? storage : storage + Block, r->read_size, NULL, &r->ov);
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
    CHECK(done ? n == tail->read_size : (probe == ERROR_IO_INCOMPLETE && submit[last] == ERROR_IO_PENDING));
    /* Emit only after the probe so stdout cannot delay sampling. */
    for (DWORD k = 1; k <= 3; k += 2) record("read", k, submit[k], requests[k].read_size);
    record("stop", 0, 0, 0);
    record("terminal", first, 0, requests[first].read_size);
    record("probe", last, probe, 0);
    for (DWORD i = 0; i < 2; ++i) {
        DWORD k = i ? last : first;
        if (i) terminal(last, ERROR_SUCCESS);
        Request *r = &requests[k];
        BYTE *bytes = k == 1 ? storage : storage + Block;
        for (DWORD j = 0; j < r->read_size; ++j) CHECK(bytes[j] == 0x41);
        for (DWORD j = 0; j < Block; ++j) CHECK(result[j] == 0xcc);
        record("private", k, 0, r->read_size);
        CHECK(CloseHandle(r->file) && CloseHandle(r->ov.hEvent));
    }
    CHECK(VirtualFree(storage, 0, MEM_RELEASE));
    if (!done) {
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

int main(int argc, char **argv)
{
    CHECK(argc == 2);
    cancelled = !strcmp(argv[1], "cancel");
    int reverse = !strcmp(argv[1], "reverse");
    int early = !strcmp(argv[1], "committed");
    int discard_first = !strcmp(argv[1], "drop-first");
    int drain = early || discard_first || !strcmp(argv[1], "drain-first");
    int revoke_first = !strcmp(argv[1], "revoke-first");
    int inflight = revoke_first || !strcmp(argv[1], "inflight");
    int two = !strcmp(argv[1], "two");
    CHECK(two || inflight || drain || reverse || cancelled || !strcmp(argv[1], "forward"));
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
    blocker = CreateFileW(L"hold.tmp", GENERIC_READ | GENERIC_WRITE | DELETE, Share, NULL,
        CREATE_NEW, FILE_ATTRIBUTE_TEMPORARY | FILE_FLAG_DELETE_ON_CLOSE, NULL);
    CHECK(blocker != INVALID_HANDLE_VALUE);
    if (two) return two_reads();
    if (inflight) return inflight_case(revoke_first);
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
