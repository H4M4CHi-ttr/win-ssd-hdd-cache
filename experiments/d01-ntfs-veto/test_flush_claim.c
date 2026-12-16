/* The tested gate uses real interlocked operations. No files or devices. */
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <stdio.h>

static DWORD wait_result;
static BOOL signal_ok, flush_ok;
static unsigned calls;
static volatile LONG *stop_before_claim;

static BOOL stub_set(HANDLE h) { (void)h; return signal_ok; }
static DWORD stub_wait(HANDLE h, DWORD ms)
{
    (void)h; (void)ms;
    if (stop_before_claim) InterlockedOr(stop_before_claim, 8);
    return wait_result;
}
static BOOL stub_flush(HANDLE h) { (void)h; ++calls; return flush_ok; }

#define SetEvent stub_set
#define WaitForSingleObject stub_wait
#define FlushFileBuffers stub_flush
enum { Block = 4096, LimitMs = 3000 };
#include "flush_claim.h"

#define REQUIRE(x) do { if (!(x)) { fprintf(stderr, "claim test line %d\n", __LINE__); return 1; } } while (0)

int main(void)
{
    for (LONG bit = 1; bit <= 2; ++bit) {
        LONG other = 3 - bit;
        {
            FlushRace r = {0};
            calls = 0;
            r.bits = bit;
            signal_ok = flush_ok = TRUE;
            wait_result = WAIT_OBJECT_0;
            stop_before_claim = &r.bits;
            REQUIRE(publish_and_claim(&r, &r.writer, other) != 0);
            stop_before_claim = NULL;
            REQUIRE(!calls && !r.writer.issued && r.bits == 11);
        }
        for (int failed = 0; failed < 2; ++failed) {
            FlushRace r = {0};
            calls = 0;
            signal_ok = flush_ok = TRUE;
            wait_result = failed ? WAIT_FAILED : WAIT_TIMEOUT;
            REQUIRE(publish_and_claim(&r, &r.prior, bit) != 0);
            wait_result = WAIT_OBJECT_0;
            DWORD late = publish_and_claim(&r, &r.writer, other);
            REQUIRE(!calls && !r.prior.issued && !r.writer.issued && late != 0);
        }
        {
            FlushRace r = {0};
            r.bits = bit;
            calls = 0;
            signal_ok = FALSE;
            REQUIRE(publish_and_claim(&r, &r.writer, other) != 0);
            signal_ok = TRUE;
            REQUIRE(publish_and_claim(&r, &r.prior, bit) != 0);
            REQUIRE(!calls && !r.prior.issued && !r.writer.issued);
        }
        for (int failed = 0; failed < 2; ++failed) {
            FlushRace r = {0};
            calls = 0;
            r.bits = bit;
            flush_ok = !failed;
            wait_result = WAIT_OBJECT_0;
            DWORD winner = publish_and_claim(&r, &r.writer, other);
            REQUIRE((winner != 0) == failed && r.writer.issued && calls == 1);
            REQUIRE(publish_and_claim(&r, &r.prior, bit) == 0);
            REQUIRE(!r.prior.issued && calls == 1);
            wait_result = WAIT_TIMEOUT;
            REQUIRE(publish_and_claim(&r, &r.prior, bit) != 0);
            REQUIRE((r.bits & 7) == 7 && !r.prior.issued && calls == 1);
        }
    }
    puts("D01_FLUSH_CLAIM_PASS");
    return 0;
}
