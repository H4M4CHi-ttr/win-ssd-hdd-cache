/* Windows x64 host-only observation for D01 #116. Use the SDK inline
 * validator as supplied. No device handle, submitted control or I/O buffer. */
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <devioctl.h>
#include <ntddstor.h>
#include <stddef.h>
#include <stdio.h>

typedef struct {
    DEVICE_DSM_INPUT header;
    DEVICE_DSM_RANGE ranges[2];
} TrimInput;

_Static_assert(sizeof(DEVICE_DSM_INPUT) == 28 && sizeof(DEVICE_DSM_RANGE) == 16,
               "DSM layout");
_Static_assert(offsetof(TrimInput, ranges) == 32 && sizeof(TrimInput) == 64,
               "DSM table alignment");
_Static_assert(DeviceDsmAction_Trim == 1 && DEVICE_DSM_FLAG_ENTIRE_DATA_SET_RANGE == 1,
               "Trim action and entire-set flag are different fields");
_Static_assert(DEVICE_DSM_FLAG_TRIM_NOT_FS_ALLOCATED == DeviceDsmActionFlag_NonDestructive,
               "same bit position, different meanings");

typedef struct {
    const char *name;
    ULONG flags;
    ULONG input_bytes;
    ULONG table_bytes;
    DEVICE_DSM_RANGE first, second;
    BOOLEAN expected;
} Sample;

/* Compare with a hypothetical 64 MiB disk and [1,63) MiB data partition.
 * "expected" is the SDK helper's result, not a decision to allow an operation. */
static const Sample samples[] = {
    {"data",          0, 48, 16, {2097152, 4096}, {0}, TRUE},
    {"disk-start",    0, 48, 16, {0, 4096}, {0}, TRUE},
    {"512-only",      0, 48, 16, {2097664, 4096}, {0}, TRUE},
    {"last-block",    0, 48, 16, {67104768, 4096}, {0}, TRUE},
    {"past-end",      0, 48, 16, {67108864, 4096}, {0}, TRUE},
    {"two-data",      0, 64, 32, {2097152, 4096}, {4194304, 4096}, TRUE},
    {"second-at-end", 0, 64, 32, {2097152, 4096}, {67108864, 4096}, TRUE},
    {"no-file",       DEVICE_DSM_FLAG_TRIM_NOT_FS_ALLOCATED, 48, 16, {2097152, 4096}, {0}, TRUE},
    {"bypass-rzat",   DEVICE_DSM_FLAG_TRIM_BYPASS_RZAT, 48, 16, {2097152, 4096}, {0}, TRUE},
    {"whole",         DEVICE_DSM_FLAG_ENTIRE_DATA_SET_RANGE, 28, 0, {0}, {0}, TRUE},
    {"whole-list",    DEVICE_DSM_FLAG_ENTIRE_DATA_SET_RANGE, 48, 16, {2097152, 4096}, {0}, FALSE},
    {"no-range",      0, 28, 0, {0}, {0}, FALSE},
    {"short-table",   0, 47, 16, {2097152, 4096}, {0}, FALSE},
};

static TrimInput sample_input(const Sample *s)
{
    TrimInput t = {0};
    t.header.Size = sizeof(t.header);
    t.header.Action = DeviceDsmAction_Trim;
    t.header.Flags = s->flags;
    t.header.DataSetRangesOffset = s->table_bytes ? offsetof(TrimInput, ranges) : 0;
    t.header.DataSetRangesLength = s->table_bytes;
    t.ranges[0] = s->first;
    t.ranges[1] = s->second;
    return t;
}

int main(void)
{
    DEVICE_DSM_DEFINITION trim = DeviceDsmDefinition_Trim;
    if (IsDsmActionNonDestructive(trim.Action) ||
        !IsDsmActionNonDestructive(DeviceDsmAction_OffloadRead) ||
        IsDsmActionNonDestructive(DeviceDsmAction_OffloadWrite)) return 1;

    for (size_t i = 0; i < sizeof(samples) / sizeof(samples[0]); ++i) {
        const Sample *s = &samples[i];
        TrimInput t = sample_input(s);
        if (s->input_bytes < sizeof(t.header) || s->input_bytes > sizeof(t)) return 2;
        BOOLEAN actual = DeviceDsmValidateInput(&trim, &t.header, s->input_bytes);
        printf("%s sdk=%u\n", s->name, (unsigned)actual);
        if (actual != s->expected) return 3;
    }
    return 0;
}
