// Turns a GameProfile into an ordered mutation plan.
//
// Pure: no I/O, no clock, no live system reads. `before` is left empty --
// filling it is `capture()`'s job during the transaction. The engine only
// decides *what should change and in what order*.
#pragma once

#include <vector>

#include "zerphyx/core/domain/game_profile.hpp"
#include "zerphyx/core/domain/mutation.hpp"
#include "zerphyx/core/domain/policy_table.hpp"

namespace zerphyx::core {

class PolicyEngine {
public:
    explicit PolicyEngine(PolicyTable policy);

    // Ordering is deliberate and matters for rollback: mutations are
    // reverted in exactly reverse order, so the cheapest and most isolated
    // changes are applied last and undone first.
    //
    //   1. services        (slowest, most disruptive)
    //   2. registry
    //   3. power plan
    //   4. process priority
    //   5. timer resolution (cheapest, process-local)
    [[nodiscard]] std::vector<Mutation> plan(const GameProfile& profile) const;

    [[nodiscard]] const PolicyTable& policy() const noexcept { return policy_; }

    // Executables the process watcher should look for.
    [[nodiscard]] std::vector<std::string> known_game_executables() const;

private:
    PolicyTable policy_;
};

}  // namespace zerphyx::core
