#ifndef D01_HOST_FLUSH_CLAIM_H
#define D01_HOST_FLUSH_CLAIM_H

/* A single file, one flush intent, two publishers. Each owns its receipt
 * until thread join. No operation is submitted under a lock. */
typedef struct {
    LONG after_publish, before_claim;
    BOOL issued;
} FlushLane;

typedef struct {
    volatile LONG bits;
    HANDLE ready, file;
    BYTE change[Block];
    FlushLane prior, writer;
} FlushRace;

static DWORD stop_flush(FlushRace *race, DWORD error)
{
    /* Compete with the 3 -> 7 claim on the same word. Preserve any claim
     * already granted. A subsequent arrival cannot clear the stop bit. */
    InterlockedOr(&race->bits, 8);
    return error;
}

static DWORD publish_and_claim(FlushRace *race, FlushLane *lane, LONG bit)
{
    lane->after_publish = InterlockedOr(&race->bits, bit) | bit;
    if (lane->after_publish & 8) return 6;
    if (lane->after_publish == 3 && !SetEvent(race->ready)) return stop_flush(race, 1);
    if (WaitForSingleObject(race->ready, LimitMs) != WAIT_OBJECT_0) return stop_flush(race, 2);
    /* Bits 1 and 2 mean that each producer has finished. Only the transition
     * from 3 to 7 owns the call. A failed call cannot refund the claim. */
    lane->before_claim = InterlockedCompareExchange(&race->bits, 7, 3);
    if (lane->before_claim == 7) return 0;
    if (lane->before_claim != 3) return 3;
    lane->issued = TRUE;
    if (!FlushFileBuffers(race->file)) return 4;
    return 0;
}

#endif
