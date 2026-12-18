/* Compile-only WDK projection and in-memory host test. No dispatch,
 * logging, allocation, completion, pending operation or lower call. */
#include "dsm_range.h"
#ifdef D01_DSM_HOST
KIRQL D01FakeIrql;
#define D01_LEVEL() D01FakeIrql
#else
#define D01_LEVEL() KeGetCurrentIrql()
#endif
_Static_assert(sizeof(DEVICE_DSM_INPUT)==28 && sizeof(DEVICE_DSM_RANGE)==16,
               "pinned layout");
_Static_assert((IOCTL_STORAGE_MANAGE_DATA_SET_ATTRIBUTES&3)==METHOD_BUFFERED,
               "public buffered request");
_Static_assert(sizeof(D01DsmSample)==272,"private scalar projection");

_IRQL_requires_max_(DISPATCH_LEVEL)
D01DsmFinding D01SnapshotDsm(_In_ PIRP irp, _Out_ D01DsmSample *out)
{
    /* PASSIVE only. The owner must have established the complete readable
     * input lifetime independently. A non-NULL address is insufficient. */
    RtlZeroMemory(out,sizeof(*out));
    if(D01_LEVEL()!=PASSIVE_LEVEL || !irp)return D01Unavailable;
    const IO_STACK_LOCATION *s=IoGetCurrentIrpStackLocation(irp);
    if(!s || s->MajorFunction!=IRP_MJ_DEVICE_CONTROL || s->MinorFunction ||
       s->Parameters.DeviceIoControl.IoControlCode!=IOCTL_STORAGE_MANAGE_DATA_SET_ATTRIBUTES)
        return D01Unavailable;
    const ULONG bytes=s->Parameters.DeviceIoControl.InputBufferLength;
    const UCHAR *buffer=irp->AssociatedIrp.SystemBuffer;
    DEVICE_DSM_INPUT h;
    if(!buffer || bytes<sizeof(h) || bytes>32+sizeof(out->Range))return D01Unavailable;
    RtlCopyMemory(&h,buffer,sizeof(h));
    out->InputBytes=bytes;
    out->Action=h.Action;
    out->Flags=h.Flags;
    if(h.Size!=sizeof(h))return D01Shape;
    if(h.Action!=DeviceDsmAction_Trim)return D01Unsupported;
    if(h.ParameterBlockOffset || h.ParameterBlockLength)return D01Shape;
    if(h.Flags==DEVICE_DSM_FLAG_ENTIRE_DATA_SET_RANGE)
        return bytes==sizeof(h) && !h.DataSetRangesLength && !h.DataSetRangesOffset
            ? D01Whole : D01Shape;
    if(h.Flags)return D01Unsupported;
    const ULONG at=h.DataSetRangesOffset,n=h.DataSetRangesLength;
    if(at!=32 || at>bytes || !n || n%sizeof(DEVICE_DSM_RANGE) ||
       n!=bytes-at || n>sizeof(out->Range))return D01Shape;
    /* Copy exactly once and examine the frozen local output. Never sample
     * uninitialised alignment bytes or the tail of a larger allocation. */
    RtlCopyMemory(out->Range,buffer+at,n);
    for(ULONG i=0;i<n/sizeof(DEVICE_DSM_RANGE);++i){
        const LONGLONG start=out->Range[i].StartingOffset;
        const ULONGLONG length=out->Range[i].LengthInBytes;
        /* This profile is disk-relative with 512 B sectors and one
         * [1,63) MiB partition. Other targets cannot use this fixture. */
        if(start<(1LL<<20) || start>=(63LL<<20) || start%512 || !length ||
           length%512 || length>(63ULL<<20)-(ULONGLONG)start){
            RtlZeroMemory(out->Range,sizeof(out->Range));
            return D01Outside;
        }
    }
    out->Count=n/sizeof(DEVICE_DSM_RANGE);
    return D01List;
}
