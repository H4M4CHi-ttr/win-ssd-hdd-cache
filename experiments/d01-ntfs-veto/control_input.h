/* #114 experimental input classifier. No P04 transport or product policy.
 * Caller owns the bound IRP, unchanged current stack, and readable declared
 * input until return, after releasing any recorder spin lock and before
 * forwarding. No allocation, pointer export, completion or output read. */
#pragma once
#pragma warning(push)
#pragma warning(disable:4324)
#include <ntddk.h>
#include <ntdddisk.h>
#include <ntddstor.h>
#pragma warning(pop)

_Static_assert(IOCTL_DISK_IS_WRITABLE==0x70024 &&
               IOCTL_DISK_GET_DRIVE_GEOMETRY==0x70000 &&
               IOCTL_STORAGE_QUERY_PROPERTY==0x2d1400 &&
               (IOCTL_STORAGE_QUERY_PROPERTY&3)==METHOD_BUFFERED,"public controls");
_Static_assert(sizeof(DISK_GEOMETRY)==24 && sizeof(STORAGE_ACCESS_ALIGNMENT_DESCRIPTOR)==28 &&
               sizeof(STORAGE_PROPERTY_QUERY)==12 &&
               FIELD_OFFSET(STORAGE_PROPERTY_QUERY,AdditionalParameters)==8 &&
               StorageDeviceProperty==0 && StorageAccessAlignmentProperty==6 &&
               PropertyStandardQuery==0,"pinned SDK");

typedef enum {
    D01Unclassified, D01Writable, D01Geometry, D01Device, D01Alignment
} D01QueryShape;

_IRQL_requires_max_(DISPATCH_LEVEL)
static inline D01QueryShape D01QueryInput(_In_opt_ PIRP irp, KIRQL current, BOOLEAN owned) {
#ifdef _KERNEL_MODE
    if(current!=KeGetCurrentIrql())return D01Unclassified;
#endif
    if(!irp || !owned || current!=PASSIVE_LEVEL)return D01Unclassified;
    const IO_STACK_LOCATION *s=IoGetCurrentIrpStackLocation(irp);
    if(!s || s->MajorFunction!=IRP_MJ_DEVICE_CONTROL || s->MinorFunction)
        return D01Unclassified;
    const ULONG code=s->Parameters.DeviceIoControl.IoControlCode;
    const ULONG n=s->Parameters.DeviceIoControl.InputBufferLength;
    const ULONG cap=s->Parameters.DeviceIoControl.OutputBufferLength;
    if(code==IOCTL_DISK_IS_WRITABLE && !n && !cap)return D01Writable;
    if(code==IOCTL_DISK_GET_DRIVE_GEOMETRY && !n && cap==sizeof(DISK_GEOMETRY)
       && irp->AssociatedIrp.SystemBuffer)return D01Geometry;
    if(code!=IOCTL_STORAGE_QUERY_PROPERTY || n!=12 || (cap!=28 && cap!=4096) ||
       !irp->AssociatedIrp.SystemBuffer)return D01Unclassified;
    ULONG words[3];
    RtlCopyMemory(words,irp->AssociatedIrp.SystemBuffer,sizeof(words));
    if(words[1]!=PropertyStandardQuery || words[2])return D01Unclassified;
    if(words[0]==StorageDeviceProperty && cap==4096)return D01Device;
    if(words[0]==StorageAccessAlignmentProperty && cap==28)return D01Alignment;
    return D01Unclassified;
}
