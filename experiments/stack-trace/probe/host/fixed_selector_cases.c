/* Windows user-mode fake-DDI proof for the build-only fixed selector. */
#include "p04_driver.h"
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

extern const unsigned char __ImageBase;
BOOLEAN P04FakeEqual(const UNICODE_STRING *, const UNICODE_STRING *, BOOLEAN);
static const WCHAR *expected_payload;
static USHORT expected_bytes;
static unsigned comparisons;

BOOLEAN RtlEqualUnicodeString(const UNICODE_STRING *left, const UNICODE_STRING *right, BOOLEAN insensitive)
{
    h_expect(insensitive && right->Buffer == expected_payload, "compare_did_not_use_mapped_payload");
    h_expect(right->Length == expected_bytes - sizeof(WCHAR) && right->MaximumLength == expected_bytes,
        "compare_descriptor_length");
    ++comparisons;
    return P04FakeEqual(left, right, insensitive);
}

/* A registry read anywhere on the fixed path must fail the test. */
NTSTATUS ZwOpenKey(PHANDLE key, ACCESS_MASK access, POBJECT_ATTRIBUTES attributes)
{
    (void)key; (void)access; (void)attributes;
    h_expect(0, "fixed_driver_read_registry");
    return STATUS_ACCESS_DENIED;
}

static void run_case(const WCHAR *pdo_id, ULONG bytes, unsigned want_attach, unsigned want_compare)
{
    static const WCHAR registry_trap[] = L"P04REVIEW\\MODEL_T2\\OTHER";
    UNICODE_STRING path;
    h_reset();
    comparisons = 0;
    h_set_selector(registry_trap, (ULONG)sizeof(registry_trap), REG_SZ, STATUS_SUCCESS);
    RtlInitUnicodeString(&path, L"\\Registry\\Machine\\System\\CurrentControlSet\\Services\\P04Fixture");
    h_expect(DriverEntry(h_driver(), &path) == STATUS_SUCCESS, "host_entry");
    h_expect(h_driver()->DriverExtension->AddDevice == P04AddDevice, "registered_callback");
    h_set_property(pdo_id, bytes, DEVPROP_TYPE_STRING, STATUS_SUCCESS);
    h_expect(h_driver()->DriverExtension->AddDevice(h_driver(), h_pdo()) == STATUS_SUCCESS, "host_add_device");
    h_expect(comparisons == want_compare, "selector_gate");
    h_expect(h_count_operation(H_ATTACH_OK, NULL) == want_attach, "attach_count");
    h_expect(h_count_operation(H_CREATE_CDO, NULL) == want_attach, "control_count");
    h_expect(h_count_operation(H_CREATE_FDO, NULL) == want_attach, "filter_count");
    if (want_attach) {
        PIRP remove = h_request(IRP_MJ_PNP, IRP_MN_REMOVE_DEVICE);
        h_expect(h_dispatch(h_fdo(), remove) == STATUS_SUCCESS, "remove_fixture");
    }
    h_expect(h_live_devices() == 0 && h_open_handles() == 0 && h_pending_requests() == 0, "fixture_leak");
    h_driver()->DriverUnload(h_driver());
}

int main(int argc, char **argv)
{
    static const WCHAR a[] = L"p04review\\model_t2\\unit_a";
    static const WCHAR b[] = L"P04REVIEW\\MODEL_T2\\UNIT_B";
    static const WCHAR other[] = L"P04REVIEW\\MODEL_T2\\OTHER";
    unsigned valid;
    if (argc != 4) return 2;
    valid = strcmp(argv[3], "invalid") != 0;
    if (valid && strcmp(argv[3], "A") != 0 && strcmp(argv[3], "B") != 0) return 2;
    expected_payload = (const WCHAR *)((uintptr_t)&__ImageBase + strtoul(argv[1], NULL, 10));
    expected_bytes = (USHORT)strtoul(argv[2], NULL, 10);
    run_case(a, (ULONG)sizeof(a), strcmp(argv[3], "A") == 0, valid);
    run_case(b, (ULONG)sizeof(b), strcmp(argv[3], "B") == 0, valid);
    run_case(other, (ULONG)sizeof(other), 0, valid);
    printf("P04_FIXED_HOST_OK mode=%s comparisons=%u cases=3\n", argv[3], valid * 3u);
    return 0;
}
