#include "p04_fixed_selector.h"

#ifdef P04_LAB_FIXED_SELECTOR
#define P04_LAB_SELECTOR_TEXT L"P04REVIEW\\MODEL_T2\\UNIT_A"

_Static_assert(sizeof(P04_LAB_SELECTOR_TEXT) <= sizeof(P04LabSelector.Text),
    "fixed selector must fit with its final NUL");

#if defined(_MSC_VER)
#pragma section(".p04id", read)
__declspec(allocate(".p04id"))
#endif
const P04FixedSelector P04LabSelector = {
    REG_SZ,
    (ULONG)sizeof(P04_LAB_SELECTOR_TEXT),
    P04_LAB_SELECTOR_TEXT
};
#endif
