// Compile as C so the Objective-C++ provider must export unmangled entry points.
// Link only. No presenter, security scope, signing identity or app is required.
#include "picker.h"

static uint64_t (*volatile start)(void *, const char *,
    CVPickerResult (*)(uint64_t, const char *), void (*)(uint64_t, CVPickerResult)) = CVPickerStart;
static void (*volatile cancel)(uint64_t) = CVPickerCancel;

int main(void) {
    return !start || !cancel;
}
