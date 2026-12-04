/* Test-only client. It inherits only standard I/O pipes and cannot accept a disk or file path. */
#pragma comment(lib, "advapi32.lib")

static BOOL crc_non_elevated(void) {
    HANDLE token;
    TOKEN_ELEVATION elevation;
    DWORD size = 0;
    if (!OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &token)) return FALSE;
    BOOL ok = GetTokenInformation(token, TokenElevation, &elevation, sizeof elevation, &size) &&
        size == sizeof elevation && elevation.TokenIsElevated == 0;
    CloseHandle(token);
    return ok;
}

static int crc_receiver(const wchar_t *guid_text, const wchar_t *parent_text) {
    if (!crc_non_elevated()) return 2;
    puts("RECEIVER_TOKEN elevated=0");
    GUID guid;
    wchar_t canonical[40], pipe_name[128], parent_check[16], *end = NULL;
    if (wcslen(guid_text) != 38 || FAILED(CLSIDFromString(guid_text, &guid)) ||
        !StringFromGUID2(&guid, canonical, ARRAYSIZE(canonical)) || _wcsicmp(canonical, guid_text)) return 2;
    unsigned long parent = wcstoul(parent_text, &end, 10);
    if (!parent || !end || *end || swprintf_s(parent_check, ARRAYSIZE(parent_check), L"%lu", parent) < 0 ||
        wcscmp(parent_text, parent_check)) return 2;
    if (swprintf_s(pipe_name, ARRAYSIZE(pipe_name), L"\\\\.\\pipe\\file-cache-%ls\\0", canonical) < 0) return 2;

    HANDLE conn = CreateFileW(pipe_name, GENERIC_READ | GENERIC_WRITE, 0, NULL, OPEN_EXISTING,
        SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION, NULL);
    if (conn == INVALID_HANDLE_VALUE) return 3;
    int result = 3;
    ULONG server = 0;
    DWORD mode = PIPE_READMODE_MESSAGE, size = 0;
    SPD_IOCTL_STORAGE_UNIT_PARAMS geometry = {0};
    if (GetFileType(conn) != FILE_TYPE_PIPE || !GetNamedPipeServerProcessId(conn, &server) ||
        server != parent || !SetNamedPipeHandleState(conn, &mode, NULL, NULL) ||
        !ReadFile(conn, &geometry, sizeof geometry, &size, NULL) || size != sizeof geometry ||
        memcmp(&geometry.Guid, &guid, sizeof guid) || geometry.BlockCount != 131 ||
        geometry.BlockLength != 512 || !geometry.WriteProtected || !geometry.CacheSupported ||
        geometry.UnmapSupported || geometry.MaxTransferLength != MAX_DATA) goto done;

    for (DWORD seq = 0; seq < 2; ++seq) {
        SPD_IOCTL_TRANSACT_REQ request = {0};
        request.Kind = SpdIoctlTransactReadKind;
        request.Hint = ((UINT64)GetCurrentThreadId() << 32) | seq;
        request.Op.Read.BlockAddress = 7;
        request.Op.Read.BlockCount = 2;
        BYTE outbound[FRAME] = {0};
        memcpy(outbound, &request, sizeof request);
        if (!WriteFile(conn, outbound, sizeof outbound, &size, NULL) || size != sizeof outbound) goto done;

        BYTE received[FRAME + 1024];
        memset(received, 0xcc, sizeof received);
        if (!ReadFile(conn, received, sizeof received, &size, NULL) || size < FRAME) goto done;
        SPD_IOCTL_TRANSACT_RSP reply;
        memcpy(&reply, received, sizeof reply);
        if (reply.Kind != request.Kind || reply.Hint != request.Hint) goto done;
        if (reply.Status.ScsiStatus != 0) {
            if (reply.Status.ScsiStatus != 2 || reply.Status.SenseKey != 3 || reply.Status.ASC != 0x11 ||
                reply.Status.ASCQ != 0 || size != FRAME) goto done;
            printf("RECEIVED %lu medium_error 03/11 payload=0\n", seq);
            result = 43;
            goto done;
        }
        if (size != sizeof received) goto done;
        DWORD differences = 0, first = 0;
        for (DWORD i = 0; i < sizeof crc_expected; ++i) {
            if (received[FRAME + i] != crc_expected[i]) {
                if (!differences) first = i;
                ++differences;
            }
        }
        if (differences) {
            printf("RECEIVED %lu data differences=%lu first=%lu payload=1024\n", seq, differences, first);
            result = 42;
            goto done;
        }
        printf("RECEIVED %lu data exact payload=1024\n", seq);
    }
    result = 0;
done:
    fflush(stdout);
    CloseHandle(conn);
    return result;
}

/* The worker's verdict is generated from ReadFile's returned buffer. Validate its exact
   transcript as well as termination so a crash or wrong failing assertion cannot pass. */
static BOOL crc_receiver_result(HANDLE child, HANDLE output, const wchar_t *scenario) {
    DWORD code, n, total = 0;
    char evidence[512], expected[512];
    if (WaitForSingleObject(child, 5000) != WAIT_OBJECT_0 || !GetExitCodeProcess(child, &code)) return FALSE;
    while (total < sizeof evidence - 1) {
        if (!ReadFile(output, evidence + total, (DWORD)sizeof evidence - 1 - total, &n, NULL)) {
            if (GetLastError() != ERROR_BROKEN_PIPE) return FALSE;
            break;
        }
        if (!n) break;
        total += n;
    }
    if (total == sizeof evidence - 1) return FALSE;
    evidence[total] = 0;
    const BOOL changed = !wcscmp(scenario, L"ro-client-bad-delivery");
    const BOOL failed_read = !wcscmp(scenario, L"ro-client-origin-error");
    const char *second = changed ? "1 data differences=1 first=73 payload=1024" :
        failed_read ? "1 medium_error 03/11 payload=0" : "1 data exact payload=1024";
    /* Use binary stdout in the child to make these receipts platform-independent. */
    if (sprintf_s(expected, sizeof expected, "RECEIVER_TOKEN elevated=0\nRECEIVED 0 data exact payload=1024\nRECEIVED %s\n", second) < 0 ||
        total != strlen(expected) || memcmp(evidence, expected, total) ||
        code != (changed ? 42u : failed_read ? 43u : 0u)) return FALSE;
    fputs(evidence, stderr);
    fprintf(stderr, "RECEIVER_REAPED code=%lu\n", code);
    return TRUE;
}
