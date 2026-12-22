// Source-only here: Apple SDK unavailable and this task forbids recompilation.
#include "picker_provider.hpp"
#include <cassert>
using cavetto_ios::ProviderRequest;
int main() {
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
