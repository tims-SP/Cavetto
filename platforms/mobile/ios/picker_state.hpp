#pragma once
#include "picker.h"
#include <utility>

namespace cavetto_ios {
// UIKit may change scene or detach the tapped window between queue turns.
inline bool current_window(bool sameWindow, bool sameScene, bool visible, bool foreground) {
    return sameWindow && sameScene && visible && foreground;
}

// Main queue only. Never recycle a token, even after a host reload.
class PickerState {
    uint64_t next = 1;
    uint64_t active = 0;
    bool reading = false;
    CVPickerDone callback = nullptr;

public:
    uint64_t begin(CVPickerDone done) {
        if (active || !done || !next) return 0;
        callback = done;
        reading = false;
        active = next++;
        return active;
    }

    bool waiting(uint64_t id) const {
        return id && id == active && !reading;
    }

    bool select(uint64_t id) {
        if (!waiting(id)) return false;
        reading = true;
        return true;
    }

    bool finish(uint64_t id, CVPickerResult result) {
        if (!id || id != active) return false;
        active = 0;
        std::exchange(callback, nullptr)(id, result);
        return true;
    }
};

template<class Start, class Stop, class Read>
CVPickerResult scoped_read(Start start, Stop stop, Read read) {
    if (!start()) return CVPickerDenied;
    struct Scope {
        Stop& release;
        ~Scope() { release(); }
    } scope{stop};
    return read();
}
} // namespace cavetto_ios
