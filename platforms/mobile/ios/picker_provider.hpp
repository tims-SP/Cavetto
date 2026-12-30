#pragma once
#include "picker.h"
#include <cstdint>
#include <memory>
#include <mutex>
#include <string>
#include <utility>
#include <vector>

namespace cavetto_ios {
// Transport fence only, not an authorization. The caller holds the Core lease
// through Read and rechecks it inside Publish. This never enables a capability.
class ProviderRequest {
    struct Identity {
        uint64_t token;
        std::string lease, generation;
        bool operator==(const Identity& other) const {
            return token == other.token && lease == other.lease && generation == other.generation;
        }
    };
    std::mutex mutex;
    Identity identity;
    bool live = true;
    bool reading = false;
    std::unique_ptr<std::vector<uint8_t>> staged;
public:
    ProviderRequest(uint64_t token, std::string lease, std::string generation)
        : identity{token, std::move(lease), std::move(generation)}, live(token != 0 && !identity.lease.empty() && !identity.generation.empty()) {}

    template<class Validate, class Read>
    CVPickerResult read(uint64_t token, const std::string& lease,
                        const std::string& generation, Validate validate, Read operation) {
        const Identity expected{token, lease, generation};
        {
            std::lock_guard<std::mutex> lock(mutex);
            if (!live || reading || !(identity == expected)) return CVPickerCancelled;
            reading = true;
        }
        if (!validate()) return CVPickerDenied;
        auto data = std::make_unique<std::vector<uint8_t>>();
        CVPickerResult result = operation(*data);
        const bool admitted = result != CVPickerSelected || validate();
        std::lock_guard<std::mutex> lock(mutex);
        if (!live || !(identity == expected)) return CVPickerCancelled;
        if (result == CVPickerSelected && admitted) staged = std::move(data);
        else if (result == CVPickerSelected) return CVPickerDenied;
        return result;
    }

    // Done may precede the worker returning. Mark retired before releasing the
    // staged buffer; an old worker can no longer stage into this request.
    template<class Validate, class Publish>
    bool done(uint64_t token, CVPickerResult result, Validate validate, Publish publish) {
        std::unique_ptr<std::vector<uint8_t>> data;
        {
            std::lock_guard<std::mutex> lock(mutex);
            if (!live || identity.token != token) return false;
            live = false;
            data = std::move(staged);
        }
        if (result != CVPickerSelected || !data || !validate()) return false;
        // Publish must use Core's original subject/lease/generation-checked
        // operation, never write files merely because this fence returned data.
        return publish(*data);
    }
};
} // namespace cavetto_ios
