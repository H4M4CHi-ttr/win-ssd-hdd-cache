#pragma once
#ifndef _WIN64
#error This experiment requires the Windows x64 SDK layout.
#endif
#define WIN32_LEAN_AND_MEAN
#define NOMINMAX
#include <windows.h>
#include <initguid.h>
#include <evntrace.h>
#include <evntcons.h>
#include <evntprov.h>
#include <array>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <limits>
#include <string>
#include <stdexcept>
#include <vector>

namespace d01 {
using U = std::uint64_t;
using Row = std::array<U,16>;
static_assert(sizeof(Row)==128 && sizeof(void*)==8);
inline constexpr GUID provider{0x41084e50,0xd91b,0x46dd,{0x8b,0x03,0x18,0xa9,0xbd,0x3f,0x4c,0xf1}};
inline constexpr GUID disk{0x3d6fa8d4,0xfe05,0x11d0,{0x9d,0xda,0x00,0xc0,0x4f,0xd7,0xba,0x7c}};
inline constexpr GUID file{0x90cbdc39,0x4a3e,0x11d1,{0x84,0xf4,0x00,0x00,0xf8,0x04,0x64,0xe3}};
inline constexpr GUID image{0x2cb15d1d,0x5fc1,0x11d2,{0xab,0xe1,0x00,0xa0,0xc9,0x11,0xf5,0x18}};
constexpr U mark=1, trailer=99;
constexpr U dispatch=1, observed=2, other_p04=3, partition=4, disk_class=5, class_lib=6, port=7;
constexpr DWORD flags=EVENT_TRACE_FLAG_DRIVER | EVENT_TRACE_FLAG_DISK_IO |
    EVENT_TRACE_FLAG_DISK_FILE_IO | EVENT_TRACE_FLAG_FILE_IO | EVENT_TRACE_FLAG_FILE_IO_INIT |
    EVENT_TRACE_FLAG_IMAGE_LOAD | EVENT_TRACE_FLAG_PROCESS;
constexpr unsigned max_rows=240000;
inline void check(bool ok, const char* why) { if (!ok) throw std::runtime_error(why); }
}
