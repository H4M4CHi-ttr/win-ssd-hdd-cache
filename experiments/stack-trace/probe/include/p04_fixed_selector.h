#ifndef WIN_CACHE_P04_FIXED_SELECTOR_H
#define WIN_CACHE_P04_FIXED_SELECTOR_H

#ifdef P04_LAB_FIXED_SELECTOR
#include "p04_driver.h"

typedef struct {
    ULONG Type;
    ULONG Bytes;
    WCHAR Text[P04_SELECTOR_UNITS];
} P04FixedSelector;
_Static_assert(sizeof(P04FixedSelector) == 1032, "fixed PE record width");
_Static_assert(FIELD_OFFSET(P04FixedSelector, Text) == 8, "fixed PE payload offset");

extern const P04FixedSelector P04LabSelector;
BOOLEAN P04MatchLabSelector(const UNICODE_STRING *actual);
#endif

#endif
