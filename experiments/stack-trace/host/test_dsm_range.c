/* D01 #116. Same WDK layout as the existing owner test. No device call. */
#define D01_DSM_HOST
#include "dsm_range.c"
#include <stdio.h>
#include <string.h>

#define CHECK(x) do {if(!(x)){fprintf(stderr,"range snapshot at %d\n",__LINE__);return 2;}} while(0)
typedef struct {DEVICE_DSM_INPUT header; DEVICE_DSM_RANGE range[2];} Example;

int main(void) {
    Example q={0};
    q.header.Size=sizeof(q.header);
    q.header.Action=DeviceDsmAction_Trim;
    q.header.DataSetRangesOffset=32;
    q.header.DataSetRangesLength=32;
    q.range[0].StartingOffset=2097152;
    q.range[0].LengthInBytes=4096;
    q.range[1].StartingOffset=4194304;
    q.range[1].LengthInBytes=512;
    IO_STACK_LOCATION s={0};
    IRP r={0};
    r.CurrentLocation=1;
    r.StackCount=1;
    s.MajorFunction=IRP_MJ_DEVICE_CONTROL;
    s.Parameters.DeviceIoControl.IoControlCode=IOCTL_STORAGE_MANAGE_DATA_SET_ATTRIBUTES;
    s.Parameters.DeviceIoControl.InputBufferLength=sizeof(q);
    r.Tail.Overlay.CurrentStackLocation=&s;
    r.AssociatedIrp.SystemBuffer=&q;
    D01DsmSample out;
    IRP before=r;
    IO_STACK_LOCATION old=s;
    Example source=q;
    CHECK(D01SnapshotDsm(&r,&out)==D01List && out.Count==2 && out.Range[1].StartingOffset==4194304);
    CHECK(!memcmp(&s,&old,sizeof(s)) && !memcmp(&r,&before,sizeof(r)) && !memcmp(&q,&source,sizeof(q)));
    q.range[1].StartingOffset=(63LL<<20)-512;
    CHECK(D01SnapshotDsm(&r,&out)==D01List && out.Range[1].LengthInBytes==512);
    q.range[1].LengthInBytes=1024;
    CHECK(D01SnapshotDsm(&r,&out)==D01Outside && !out.Count && !out.Range[0].LengthInBytes);
    q.range[1].StartingOffset=0x7ffffffffffffe00LL;
    CHECK(D01SnapshotDsm(&r,&out)==D01Outside);
    q.range[1].StartingOffset=-512;
    CHECK(D01SnapshotDsm(&r,&out)==D01Outside);
    q.range[1].StartingOffset=4194305;
    CHECK(D01SnapshotDsm(&r,&out)==D01Outside);
    q=source;
    q.header.DataSetRangesLength=16;
    s.Parameters.DeviceIoControl.InputBufferLength=48;
    q.range[1].StartingOffset=-1; /* beyond the declared length */
    CHECK(D01SnapshotDsm(&r,&out)==D01List && out.Count==1 && !out.Range[1].LengthInBytes);
    q.range[0].StartingOffset=2101248;
    r.Flags=IRP_BUFFERED_IO;
    CHECK(D01SnapshotDsm(&r,&out)==D01List && out.Range[0].StartingOffset==2101248);
    q.header.Flags=DEVICE_DSM_FLAG_TRIM_NOT_FS_ALLOCATED;
    CHECK(D01SnapshotDsm(&r,&out)==D01Unsupported && !out.Count);
    q.header.Flags=0;
    q.header.DataSetRangesOffset=0xfffffff8;
    CHECK(D01SnapshotDsm(&r,&out)==D01Shape);
    q.header.DataSetRangesOffset=0;q.header.DataSetRangesLength=0;
    q.header.Flags=DEVICE_DSM_FLAG_ENTIRE_DATA_SET_RANGE;
    s.Parameters.DeviceIoControl.InputBufferLength=28;
    CHECK(D01SnapshotDsm(&r,&out)==D01Whole && !out.Count);
    q.header.Action=DeviceDsmAction_OffloadWrite;
    CHECK(D01SnapshotDsm(&r,&out)==D01Unsupported && !out.Count);
    r.AssociatedIrp.SystemBuffer=(PVOID)1;
    s.Parameters.DeviceIoControl.InputBufferLength=27;
    CHECK(D01SnapshotDsm(&r,&out)==D01Unavailable);
    s.Parameters.DeviceIoControl.InputBufferLength=48;
    D01FakeIrql=APC_LEVEL;
    CHECK(D01SnapshotDsm(&r,&out)==D01Unavailable);
    D01FakeIrql=PASSIVE_LEVEL;
    s.MajorFunction=IRP_MJ_INTERNAL_DEVICE_CONTROL;
    CHECK(D01SnapshotDsm(&r,&out)==D01Unavailable);
    s.MajorFunction=IRP_MJ_DEVICE_CONTROL;
    r.AssociatedIrp.SystemBuffer=NULL;
    CHECK(D01SnapshotDsm(&r,&out)==D01Unavailable && !out.Count);
    puts("D01 DSM range: bounded private projection, no transfer authority");
    return 0;
}
