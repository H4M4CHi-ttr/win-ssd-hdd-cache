/* D01 #116, scalar laboratory evidence only. No production or P04 ABI.
 * The caller owns disjoint, resident output for the duration of this call
 * and a stable buffered IRP on the separately bound synthetic 64 MiB LU.
 * Never infer ownership, device identity or permission from this sample. */
#pragma once
#pragma warning(push)
#pragma warning(disable:4324)
#include <ntddk.h>
#include <ntddstor.h>
#pragma warning(pop)

#ifdef D01_DSM_HOST
extern KIRQL D01FakeIrql;
#endif
typedef enum {D01Unavailable, D01Unsupported, D01Shape, D01Outside, D01Whole, D01List} D01DsmFinding;
typedef struct {
    ULONG InputBytes,Action,Flags,Count;
    DEVICE_DSM_RANGE Range[16];
} D01DsmSample;
_IRQL_requires_max_(DISPATCH_LEVEL)
D01DsmFinding D01SnapshotDsm(_In_ PIRP irp, _Out_ D01DsmSample *out);
