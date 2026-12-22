// Portable transport tests. UIKit and Core authorization are separate checks.
#include "picker_provider.hpp"
#include "picker_state.hpp"
#include <cassert>
#include <future>
using cavetto_ios::ProviderRequest;
// Hold a coordinated read open across cancellation and a successful retry.
// The retired worker must release only its own scope and cannot publish.
static void cancel_during_read() {
    cavetto_ios::PickerState state;
    static int callbacks;
    auto done = [](uint64_t, CVPickerResult) { ++callbacks; };
    auto live = [] { return true; };
    auto first = state.begin(done);
    assert(state.select(first));
    ProviderRequest old(first, "lease-A", "gen-A");
    std::promise<void> reading, resume;
    auto started = reading.get_future();
    auto proceed = resume.get_future();
    int releases = 0;
    auto worker = std::async(std::launch::async, [&] {
        return cavetto_ios::scoped_read(live, [&] { ++releases; }, [&] {
            return old.read(first, "lease-A", "gen-A", live, [&](auto& bytes) {
                reading.set_value();
                proceed.wait();
                bytes.push_back(1);
                return CVPickerSelected;
            });
        });
    });
    started.wait();
    int publications = 0;
    auto publish = [&](const auto& bytes) {
        ++publications;
        return bytes.size() == 1 && bytes.front() == 2;
    };
    assert(state.finish(first, CVPickerCancelled));
    assert(!old.done(first, CVPickerCancelled, live, publish));
    auto retry = state.begin(done);
    assert(retry != first && state.select(retry));
    ProviderRequest current(retry, "lease-B", "gen-B");
    assert(current.read(retry, "lease-B", "gen-B", live, [](auto& bytes) {
        bytes.push_back(2);
        return CVPickerSelected;
    }) == CVPickerSelected);
    resume.set_value();
    auto late = worker.get();
    assert(late == CVPickerCancelled && releases == 1);
    assert(!state.finish(first, late) && !old.done(first, CVPickerSelected, live, publish));
    assert(publications == 0 && callbacks == 1);
    assert(state.finish(retry, CVPickerSelected));
    assert(current.done(retry, CVPickerSelected, live, publish));
    assert(publications == 1 && callbacks == 2);
}

int main() {
    cancel_during_read();
    int publications = 0;
    auto publish = [&](const std::vector<uint8_t>& bytes) { ++publications; return bytes.size() == 1; };
    ProviderRequest cancelled(1, "lease-A", "gen-A");
    auto result = cancelled.read(1, "lease-A", "gen-A", [] { return true; }, [&](auto& bytes) {
        assert(!cancelled.done(1, CVPickerCancelled, [] { return true; }, publish));
        bytes.push_back(1);
        return CVPickerSelected;
    });
    assert(result == CVPickerCancelled && publications == 0);
    assert(!cancelled.done(1, CVPickerSelected, [] { return true; }, publish));
    ProviderRequest wrong(2, "lease-B", "gen-B");
    assert(wrong.read(2, "lease-B", "old-generation", [] { return true; }, [](auto&) { return CVPickerSelected; }) == CVPickerCancelled);
    assert(wrong.read(2, "lease-B", "gen-B", [] { return false; }, [](auto&) { return CVPickerSelected; }) == CVPickerDenied);
    ProviderRequest ready(3, "lease-C", "gen-C");
    assert(ready.read(3, "lease-C", "gen-C", [] { return true; }, [](auto& bytes) { bytes.push_back(1); return CVPickerSelected; }) == CVPickerSelected);
    assert(!ready.done(3, CVPickerSelected, [] { return false; }, publish));
    assert(publications == 0);
    ProviderRequest valid(4, "lease-D", "gen-D");
    assert(valid.read(4, "lease-D", "gen-D", [] { return true; }, [](auto& bytes) { bytes.push_back(1); return CVPickerSelected; }) == CVPickerSelected);
    assert(valid.done(4, CVPickerSelected, [] { return true; }, publish));
    assert(!valid.done(4, CVPickerSelected, [] { return true; }, publish));
    assert(publications == 1);
    ProviderRequest no_stage(5, "lease-E", "gen-E");
    assert(!no_stage.done(5, CVPickerSelected, [] { return true; }, publish));
    ProviderRequest retired(6, "lease-F", "gen-F");
    assert(retired.read(6, "lease-F", "gen-F", [] { return true; }, [](auto& bytes) { bytes.push_back(1); return CVPickerSelected; }) == CVPickerSelected);
    assert(!retired.done(7, CVPickerSelected, [] { return true; }, publish));
    assert(!retired.done(6, CVPickerCancelled, [] { return true; }, publish));
    assert(!retired.done(6, CVPickerSelected, [] { return true; }, publish));
    ProviderRequest invalid(0, "", "");
    assert(invalid.read(0, "", "", [] { return true; }, [](auto&) { return CVPickerSelected; }) == CVPickerCancelled);
    assert(publications == 1);

}
