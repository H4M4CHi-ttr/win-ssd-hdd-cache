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

static void start_driver(void)
{
    static const WCHAR registry_trap[] = L"P04REVIEW\\MODEL_T2\\OTHER";
    UNICODE_STRING path;
    h_reset();
    comparisons = 0;
    h_set_selector(registry_trap, (ULONG)sizeof(registry_trap), REG_SZ, STATUS_SUCCESS);
    RtlInitUnicodeString(&path, L"\\Registry\\Machine\\System\\CurrentControlSet\\Services\\P04Fixture");
    h_expect(DriverEntry(h_driver(), &path) == STATUS_SUCCESS, "host_entry");
    h_expect(h_driver()->DriverExtension->AddDevice == P04AddDevice, "registered_callback");
}

static void run_case(const WCHAR *pdo_id, ULONG bytes, unsigned want_attach, unsigned want_compare)
{
    start_driver();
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

static unsigned offers, attachments;

static void offer(PDEVICE_OBJECT pdo, const WCHAR *id, ULONG bytes, NTSTATUS property, unsigned attach)
{
    unsigned before = h_count_operation(H_ATTACH_OK, NULL);
    unsigned filters = h_count_operation(H_CREATE_FDO, NULL);
    unsigned controls = h_count_operation(H_CREATE_CDO, NULL);
    unsigned checks = comparisons;
    h_offer_pdo(pdo);
    h_set_property(id, bytes, DEVPROP_TYPE_STRING, property);
    h_expect(h_driver()->DriverExtension->AddDevice(h_driver(), pdo) == STATUS_SUCCESS, "offer_status");
    h_expect(comparisons == checks + (NT_SUCCESS(property) ? 1u : 0u), "property_gate");
    h_expect(h_count_operation(H_CREATE_FDO, NULL) == filters + attach, "no_unexpected_filter");
    h_expect(h_count_operation(H_CREATE_CDO, NULL) == controls + attach, "no_unexpected_control");
    h_expect(h_count_operation(H_ATTACH_OK, NULL) == before + attach, "offer_attach");
    ++offers;
    attachments += h_count_operation(H_ATTACH_OK, NULL) - before;
}

static void remove_target(void)
{
    PIRP remove = h_request(IRP_MJ_PNP, IRP_MN_REMOVE_DEVICE);
    h_expect(h_dispatch(h_fdo(), remove) == STATUS_SUCCESS, "scope_remove");
    h_expect(h_live_devices() == 0 && h_open_handles() == 0 && h_pending_requests() == 0, "scope_leak");
    h_expect(h_count_operation(H_DETACH, NULL) == 1, "scope_detached_once");
}

static void run_scope(const WCHAR *id, const WCHAR *other, ULONG bytes)
{
    DEVICE_OBJECT sibling = {0}, original = {0}, replacement = {0};
    start_driver();
    offer(&sibling, other, bytes, STATUS_SUCCESS, 0);
    offer(&original, id, bytes, STATUS_DEVICE_NOT_READY, 0);
    h_expect(!h_live_devices(), "scope_initial");
    offer(&original, id, bytes, STATUS_SUCCESS, 1);
    PDEVICE_OBJECT filter = h_fdo(), control = h_cdo();
    offer(&sibling, other, bytes, STATUS_SUCCESS, 0);
    /* Deliberate ID collision, not a claim about Windows enumeration. */
    offer(&replacement, id, bytes, STATUS_SUCCESS, 0);
    h_expect(h_fdo() == filter && h_cdo() == control && h_live_devices() == 2 &&
             !h_count_operation(H_DETACH, NULL), "scope_owner_unchanged");
    remove_target();
    offer(&replacement, id, bytes, STATUS_SUCCESS, 0);
    h_expect(!h_live_devices(), "scope_no_rebind");
    h_driver()->DriverUnload(h_driver());

    /* New driver state, same selector bytes. No previous PDO identity survives. */
    start_driver();
    offer(&replacement, id, bytes, STATUS_SUCCESS, 1);
    remove_target();
    h_driver()->DriverUnload(h_driver());

    /* Failed preparation rolls back to unbound, unlike removal after success. */
    start_driver();
    h_offer_pdo(&original);
    h_set_property(id, bytes, DEVPROP_TYPE_STRING, STATUS_SUCCESS);
    h_fail_next(H_ATTACH_FAIL);
    h_expect(h_driver()->DriverExtension->AddDevice(h_driver(), &original) == STATUS_SUCCESS,
             "rollback_add_status");
    ++offers;
    h_expect(comparisons == 1 && h_count_operation(H_ATTACH_FAIL, NULL) == 1 &&
             !h_count_operation(H_ATTACH_OK, NULL) && !h_count_operation(H_DETACH, NULL) &&
             !h_live_devices() && !h_open_handles(), "failed_preparation_rolled_back");
    offer(&replacement, id, bytes, STATUS_SUCCESS, 1);
    remove_target();
    h_driver()->DriverUnload(h_driver());
    h_offer_pdo(NULL);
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
    if (valid) {
        int first = strcmp(argv[3], "A") == 0;
        run_scope(first ? a : b, first ? b : a, (ULONG)sizeof(a));
    }
    printf("P04_FIXED_HOST_OK mode=%s comparisons=%u cases=3 scope_offers=%u scope_attachments=%u\n",
           argv[3], valid * 3u, offers, attachments);
    return 0;
}
