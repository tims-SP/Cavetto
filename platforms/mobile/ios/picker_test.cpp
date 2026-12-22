// c++ -std=c++17 -Wall -Wextra -Werror picker_test.cpp -o /tmp/picker-test && /tmp/picker-test
#include "picker_state.hpp"
#include <cassert>
#include <cstdio>
#include <initializer_list>

using namespace cavetto_ios;

static_assert(CVPickerIOError == 4 && CVPickerUnsupported == 8, "Rust picker result ABI");

static PickerState state;
static int calls;
static uint64_t last, retry;
static CVPickerResult received;

static void done(uint64_t id, CVPickerResult result) {
    ++calls;
    last = id;
    received = result;
    if (result == CVPickerCancelled) retry = state.begin(done);
}

int main() {
    for (unsigned flags = 0; flags < 16; ++flags) {
        assert(current_window(flags & 1, flags & 2, flags & 4, flags & 8) == (flags == 15));
    }
    auto first = state.begin(done);
    assert(first && !state.begin(done));
    assert(state.finish(first, CVPickerCancelled));
    assert(retry && retry != first && calls == 1 && last == first);
    assert(!state.select(first) && !state.finish(first, CVPickerSelected));
    assert(state.select(retry) && !state.select(retry));
    assert(!state.waiting(retry)); // UIKit dismissal following selection
    assert(state.finish(retry, CVPickerSelected));
    assert(!state.finish(retry, CVPickerCancelled));
    assert(calls == 2 && last == retry && received == CVPickerSelected);
    assert(!state.finish(0, CVPickerIOError) && !state.begin(nullptr));

    int starts = 0, stops = 0, reads = 0;
    auto acquire = [&]{ ++starts; return true; };
    auto release = [&]{ ++stops; };
    auto reading = state.begin(done);
    assert(state.select(reading));
    auto late = scoped_read(acquire, release, [&] {
        assert(state.finish(reading, CVPickerCancelled));
        assert(state.waiting(retry));
        return CVPickerSelected;
    });
    assert(stops == 1 && !state.finish(reading, late));
    assert(state.waiting(retry) && state.finish(retry, CVPickerIOError));
    assert(calls == 4 && last == retry && received == CVPickerIOError);

    for (auto result : {CVPickerSelected, CVPickerIOError, CVPickerInvalidFile,
                        CVPickerInvalidEncoding, CVPickerInvalidContent, CVPickerTooLarge,
                        CVPickerUnsupported}) {
        auto id = state.begin(done);
        assert(state.select(id));
        auto status = scoped_read(acquire, release, [&]{ ++reads; return result; });
        assert(status == result && stops == starts);
        assert(state.finish(id, status) && received == result);
        assert(!state.finish(id, status));
    }
    auto denied = scoped_read([]{ return false; }, release, [&]{ ++reads; return CVPickerSelected; });
    assert(denied == CVPickerDenied && stops == 8 && reads == 7 && calls == 11);
    std::puts("PASS cancel/retry, busy, duplicate, late read, error recovery, scope balance");
}
