/* #114. In-memory WDK objects and the real recorder. No OS calls or trace. */
#if defined(NDEBUG) || defined(_KERNEL_MODE)
#error Checked user-mode fixture only
#endif
#include "control_input.h"
#include "recorder.c"
#include <stdio.h>
#include <string.h>
#define CHECK(x) do{if(!(x)){fprintf(stderr,"control input at %d\n",__LINE__);return 2;}}while(0)

static WinCacheP04Recorder recorder;

int main(void) {
    IRP irp={0};
    IO_STACK_LOCATION s={0};
    UCHAR input[13]={0};
    UCHAR *q=&input[1]; /* also exercise unaligned input */
    irp.CurrentLocation=1;
    irp.StackCount=1;
    irp.Tail.Overlay.CurrentStackLocation=&s;
    irp.AssociatedIrp.SystemBuffer=q;
    s.MajorFunction=IRP_MJ_DEVICE_CONTROL;
    s.Flags=2;
    s.Parameters.DeviceIoControl.IoControlCode=IOCTL_STORAGE_QUERY_PROPERTY;
    s.Parameters.DeviceIoControl.InputBufferLength=12;
    s.Parameters.DeviceIoControl.OutputBufferLength=28;
    q[0]=6;
    CHECK(D01QueryInput(&irp, PASSIVE_LEVEL, TRUE)==D01Alignment);
    irp.Flags=IRP_BUFFERED_IO;
    CHECK(D01QueryInput(&irp, PASSIVE_LEVEL, TRUE)==D01Alignment);
    for(unsigned i=0;i<12;i++){
        q[i]^=1;
        CHECK(!D01QueryInput(&irp,PASSIVE_LEVEL,TRUE));
        q[i]^=1;
    }
    irp.AssociatedIrp.SystemBuffer=NULL;
    CHECK(!D01QueryInput(&irp,PASSIVE_LEVEL,TRUE));
    irp.AssociatedIrp.SystemBuffer=(PVOID)1; /* unreachable in every following negative */
    CHECK(!D01QueryInput(&irp,DISPATCH_LEVEL,TRUE) && !D01QueryInput(&irp,APC_LEVEL,TRUE));
    CHECK(!D01QueryInput(&irp,PASSIVE_LEVEL,FALSE));
    s.MinorFunction=1;
    CHECK(!D01QueryInput(&irp,PASSIVE_LEVEL,TRUE));
    s.MinorFunction=0;
    s.MajorFunction=IRP_MJ_INTERNAL_DEVICE_CONTROL;
    CHECK(!D01QueryInput(&irp,PASSIVE_LEVEL,TRUE));
    s.MajorFunction=IRP_MJ_DEVICE_CONTROL;
    for(unsigned n=0;n<=13;n++) {
        if(n==12)continue;
        s.Parameters.DeviceIoControl.InputBufferLength=n;
        CHECK(!D01QueryInput(&irp,PASSIVE_LEVEL,TRUE));
    }
    s.Parameters.DeviceIoControl.InputBufferLength=12;
    s.Parameters.DeviceIoControl.IoControlCode=IOCTL_STORAGE_MANAGE_DATA_SET_ATTRIBUTES;
    CHECK(!D01QueryInput(&irp,PASSIVE_LEVEL,TRUE));
    s.Parameters.DeviceIoControl.IoControlCode=IOCTL_STORAGE_QUERY_PROPERTY;
    s.Parameters.DeviceIoControl.OutputBufferLength=27;
    CHECK(!D01QueryInput(&irp,PASSIVE_LEVEL,TRUE));

    /* The seven controls below are synthetic. Use the old ID distribution,
     * not the old input values (which were not recorded). */
    win_cache_p04_init(&recorder);
    CHECK(win_cache_p04_begin(&recorder,114));
    unsigned samples=0;
    printf("[");
    for(unsigned n=1;n<=15;n++){
        const int control=(n>=2 && n<=7) || n==12;
        const ULONG code=n==2 ? IOCTL_DISK_IS_WRITABLE :
                         n==3 ? IOCTL_DISK_GET_DRIVE_GEOMETRY : IOCTL_STORAGE_QUERY_PROPERTY;
        s.MajorFunction=control?IRP_MJ_DEVICE_CONTROL:IRP_MJ_READ;
        s.Flags=(UCHAR)((n==2||n==12)?0:2);
        s.Parameters.DeviceIoControl.IoControlCode=code;
        s.Parameters.DeviceIoControl.InputBufferLength=(n<4?0:12);
        s.Parameters.DeviceIoControl.OutputBufferLength=(n==2?0:n==3?24:n==4?4096:28);
        q[0]=n==4?0:6;
        irp.AssociatedIrp.SystemBuffer=n==2?NULL:q;
        WinCacheP02Submit submit,saved;
        WinCacheP04Token token;
        WinCacheP04Stats stats;
        CHECK(win_cache_p02_submit_scalars(s.MajorFunction,0,s.Flags,0,4096,code,&submit)==0);
        CHECK(win_cache_p04_submit(&recorder,&submit,&token));
        win_cache_p04_stats(&recorder,&stats);
        CHECK(stats.attempted && stats.known_mask==7 && !stats.dropped && !stats.fault_mask);
        CHECK(win_cache_p04_saved_submit(&recorder,token,&saved));
        const IRP original=irp;
        const IO_STACK_LOCATION stack=s;
        UCHAR prior[12];memcpy(prior,q,sizeof(prior));
        const D01QueryShape shape=D01QueryInput(&irp,PASSIVE_LEVEL,TRUE);
        CHECK(!memcmp(&s,&stack,sizeof(s)) && !memcmp(&irp,&original,sizeof(irp)) &&
              !memcmp(q,prior,sizeof(prior)));
        if(control){
            CHECK(saved.control_known && saved.control_code==code && saved.flags==s.Flags);
            CHECK(shape==(n==2?D01Writable:n==3?D01Geometry:n==4?D01Device:D01Alignment));
            printf("%s[%llu,%llu,%llu,%lu,%u,%lu,%lu,%u]",samples++?",":"",
                   stats.session_id,token.request_id,stats.attempted-1,code,(unsigned)s.Flags,
                   s.Parameters.DeviceIoControl.InputBufferLength,
                   s.Parameters.DeviceIoControl.OutputBufferLength,(unsigned)shape);
        } else CHECK(!shape);
        WinCacheP02Completion done={1,0,0,0,0};
        win_cache_p04_complete(&recorder,token,&done);
        WinCacheP04Record row;
        CHECK(win_cache_p04_pop(&recorder,&row)&&row.kind==1&&row.request_id==token.request_id&&row.seq==stats.attempted-1);
        CHECK(win_cache_p04_pop(&recorder,&row)&&row.kind==2&&row.request_id==token.request_id&&row.seq==stats.attempted);
    }
    win_cache_p04_stop(&recorder);
    CHECK(win_cache_p04_seal(&recorder)&&samples==7);
    puts("]");
    return 0;
}
