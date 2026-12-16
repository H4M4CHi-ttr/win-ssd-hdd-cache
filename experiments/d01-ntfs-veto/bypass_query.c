#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <winioctl.h>
#include <stdint.h>
#include <stdio.h>
#include <stddef.h>
#include <io.h>
#include <fcntl.h>
#include <wchar.h>

_Static_assert(FSCTL_MANAGE_BYPASS_IO==0x90448,"file code");
_Static_assert(FS_BPIO_OP_QUERY==3 && FSBPIO_INFL_SKIP_STORAGE_STACK_QUERY==1,"query only");
_Static_assert(sizeof(FS_BPIO_INPUT)==24 && sizeof(FS_BPIO_OUTPUT)==352, "fixed x64 SDK");
_Static_assert(offsetof(FS_BPIO_OUTPUT,Query.OpStatus)==24 &&
    offsetof(FS_BPIO_OUTPUT,Query.FailingDriverNameLen)==28 &&
    offsetof(FS_BPIO_OUTPUT,Query.FailingDriverName)==30 &&
    offsetof(FS_BPIO_OUTPUT,Query.FailureReasonLen)==94 &&
    offsetof(FS_BPIO_OUTPUT,Query.FailureReason)==96,"query layout");

int main(int argc, char **argv) {
    (void)argv;
    if (argc!=1 || _setmode(_fileno(stdout),_O_BINARY)==-1) return 2;
    WCHAR fs[32]={0};
    FS_BPIO_INPUT in={0};
    in.Operation=FS_BPIO_OP_QUERY;
    in.InFlags=FSBPIO_INFL_SKIP_STORAGE_STACK_QUERY;
    FS_BPIO_OUTPUT out={0};
    const WCHAR path[]=L"query-only.tmp";
    HANDLE f=CreateFileW(path,GENERIC_READ|DELETE,0,NULL,CREATE_NEW,
        FILE_FLAG_DELETE_ON_CLOSE|FILE_FLAG_OPEN_REPARSE_POINT|FILE_FLAG_NO_BUFFERING,NULL);
    if (f==INVALID_HANDLE_VALUE) {fprintf(stderr,"create %lu\n",GetLastError());return 2;}
    BY_HANDLE_FILE_INFORMATION attrs={0};
    if (!GetFileInformationByHandle(f,&attrs) || attrs.nNumberOfLinks!=1 ||
        attrs.nFileSizeHigh || attrs.nFileSizeLow ||
        attrs.dwFileAttributes&(FILE_ATTRIBUTE_REPARSE_POINT|FILE_ATTRIBUTE_DIRECTORY) ||
        GetFileType(f)!=FILE_TYPE_DISK ||
        !GetVolumeInformationByHandleW(f,NULL,0,NULL,NULL,NULL,fs,32) || _wcsicmp(fs,L"NTFS")) {
        CloseHandle(f);return 3;
    }
    DWORD result[3]={0};
    BOOL ok=DeviceIoControl(f,FSCTL_MANAGE_BYPASS_IO,&in,sizeof(in),&out,sizeof(out),&result[2],NULL);
    result[0]=ok?1:0;
    result[1]=ok?0:GetLastError();
    BOOL closed=CloseHandle(f);
    if (fwrite(&in,sizeof(in),1,stdout)!=1 || fwrite(result,sizeof(result),1,stdout)!=1 ||
        fwrite(&out,sizeof(out),1,stdout)!=1 || fflush(stdout)) return 4;
    return closed?0:5;
}
