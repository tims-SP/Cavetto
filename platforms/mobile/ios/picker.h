#pragma once
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

// Host-only bridge. No capability registration or JS entry point.
typedef enum {
    CVPickerSelected, CVPickerCancelled, CVPickerDenied, CVPickerInvalidFile,
    CVPickerIOError, CVPickerTooLarge, CVPickerInvalidEncoding, CVPickerInvalidContent,
    CVPickerUnsupported = 8
} CVPickerResult;

// Worker thread, synchronous. The coordinated path is borrowed only for this call.
// Check the live token and protected roots, then stage validated content by token.
// Never retain/log the path or publish here. A cancelled read may still unwind.
typedef CVPickerResult (*CVPickerRead)(uint64_t token, const char *path);
// Main thread. Consume staged content only after rechecking the lease and generation.
// Discard staging on every other outcome, including cancellation during a read.
typedef void (*CVPickerDone)(uint64_t token, CVPickerResult result);

// Main thread only. presenter is a borrowed UIViewController*. app is a trusted
// UTF-8 display name. Zero means busy (no callback). Valid arguments required.
// Store the returned token before the next main queue turn. Cancel on teardown
// or timeout. Callback functions must outlive outstanding worker calls.
uint64_t CVPickerStart(void *presenter, const char *app, CVPickerRead read, CVPickerDone done);
typedef int (*CVPickerLive)(uint64_t token);
uint64_t CVPickerStartChecked(void *presenter, const char *app, CVPickerRead read, CVPickerDone done, CVPickerLive live);
void CVPickerCancel(uint64_t token);
// Host request Drop can occur on a worker. Enqueue cancellation on the main queue.
void CVPickerCancelFromAnyThread(uint64_t token);
// Main-thread borrow from this exact NativeView UIView; no global window lookup.
void *CVPickerPresenterForView(void *view);

#ifdef __cplusplus
}
#endif
