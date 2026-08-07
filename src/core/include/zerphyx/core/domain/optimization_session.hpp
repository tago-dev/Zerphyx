// A single optimization transaction and its lifecycle.
#pragma once

#include <cstdint>
#include <string>
#include <vector>

#include "zerphyx/core/domain/mutation.hpp"

namespace zerphyx::core {

enum class SessionStatus : std::uint8_t {
    Active = 0,     // journal open, mutations may be in flight
    Committed = 1,  // applied and verified
    Restored = 2,   // deliberately rolled back by the user
    Failed = 3,     // rolled back after a failure
    Crashed = 4,    // journal found open at startup; recovery pending
    Recovered = 5,  // a crashed session was successfully rolled back
};

[[nodiscard]] constexpr const char* to_string(SessionStatus status) noexcept {
    switch (status) {
        case SessionStatus::Active:    return "active";
        case SessionStatus::Committed: return "committed";
        case SessionStatus::Restored:  return "restored";
        case SessionStatus::Failed:    return "failed";
        case SessionStatus::Crashed:   return "crashed";
        case SessionStatus::Recovered: return "recovered";
    }
    return "unknown";
}

struct OptimizationSession {
    std::string id;
    std::string profile_name{"standard"};
    SessionStatus status{SessionStatus::Active};
    std::int64_t started_unix{0};
    std::vector<Mutation> mutations;

    [[nodiscard]] std::size_t applied_count() const noexcept {
        std::size_t count = 0;
        for (const auto& mutation : mutations) {
            if (mutation.is_applied()) {
                ++count;
            }
        }
        return count;
    }
};

}  // namespace zerphyx::core
