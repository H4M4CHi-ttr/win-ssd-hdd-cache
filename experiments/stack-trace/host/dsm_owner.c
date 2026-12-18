/* D01 #116. Host-only WDK layout fixture. No incoming IRP, handler,
 * OS handle or driver is involved. The numbers below refer only to
 * the two local objects. Never emit an address or read beyond the input. */
#pragma warning(push)
#pragma warning(disable:4324)
#include <ntddk.h>
#include <ntddstor.h>
#pragma warning(pop)
#include <stddef.h>
#include <stdio.h>
#include <string.h>

typedef struct {
    DEVICE_DSM_INPUT header;
    DEVICE_DSM_RANGE range;
    unsigned char tail[16]; /* allocation may exceed declared input */
} Example;

_Static_assert(sizeof(DEVICE_DSM_INPUT)==28 && sizeof(DEVICE_DSM_RANGE)==16, "DSM fields");
_Static_assert(offsetof(Example,range)==32 && offsetof(Example,tail)==48, "table start/end");
_Static_assert((IOCTL_STORAGE_MANAGE_DATA_SET_ATTRIBUTES & 3)==METHOD_BUFFERED, "buffered");
_Static_assert(sizeof(void*)==8, "Windows x64 only");

static void init(Example *e, LONGLONG address)
{
    memset(e,0,sizeof(*e));
    e->header.Size=sizeof(e->header);
    e->header.Action=DeviceDsmAction_Trim;
    e->header.DataSetRangesOffset=offsetof(Example,range);
    e->header.DataSetRangesLength=sizeof(e->range);
    e->range.StartingOffset=address;
    e->range.LengthInBytes=4096;
}

static void setup(IRP *r, IO_STACK_LOCATION *l, Example *e)
{
    memset(r,0,sizeof(*r));
    memset(l,0,sizeof(*l));
    r->AssociatedIrp.SystemBuffer=e;
    r->Tail.Overlay.CurrentStackLocation=l;
    l->MajorFunction=IRP_MJ_DEVICE_CONTROL;
    l->Parameters.DeviceIoControl.IoControlCode=IOCTL_STORAGE_MANAGE_DATA_SET_ATTRIBUTES;
    l->Parameters.DeviceIoControl.InputBufferLength=offsetof(Example,tail);
}

static int emit(const char *label, const IRP *r, ULONG generation,
                const IRP *original, const Example *first, const Example *second)
{
    const IO_STACK_LOCATION *l=r->Tail.Overlay.CurrentStackLocation;
    const UCHAR *bytes=(const UCHAR*)r->AssociatedIrp.SystemBuffer;
    ULONG n=l->Parameters.DeviceIoControl.InputBufferLength;
    if (!bytes || (bytes!=(const UCHAR*)first && bytes!=(const UCHAR*)second) ||
        n!=offsetof(Example,tail) || !generation || (r->Flags & IRP_BUFFERED_IO)) return 1;
    printf("%s %u %lu %u %u %08lx %lu ",label,r==original?1u:2u,generation,
           bytes==(const UCHAR*)first?1u:2u,(unsigned)l->MajorFunction,
           l->Parameters.DeviceIoControl.IoControlCode,n);
    for(ULONG i=0;i<n;i++)printf("%02x",(unsigned)bytes[i]);
    putchar('\n');
    return ferror(stdout)!=0;
}

int main(void)
{
    Example a,b;
    IRP first,other;
    IO_STACK_LOCATION x,y;
    init(&a,2097152);init(&b,2097152);
    setup(&first,&x,&a);setup(&other,&y,&a);
#define ROW(name,irp,life) if(emit(name,irp,life,&first,&a,&b)) return 1
    ROW("initial",&first,1);
    memset(a.tail,0xa5,sizeof(a.tail));
    ROW("tail",&first,1);
    /* Equality of input bytes, or even of the live buffer reference,
     * cannot identify a pending request. These are independent offers,
     * not a legal reuse of a pending IRP by the operating system. */
    ROW("peer",&other,1);
    ROW("reborn",&first,2);
    first.AssociatedIrp.SystemBuffer=&b;
    ROW("rebound",&first,1);
    first.AssociatedIrp.SystemBuffer=&a;
    init(&a,2101248);
    ROW("moved",&first,1);
    init(&a,67108864);
    ROW("outside",&first,1);
#undef ROW
    return fflush(stdout)!=0;
}
