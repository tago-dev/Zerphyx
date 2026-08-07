// The uniform contract for changing the system.
//
// This is a deliberate departure from v1, where each port had ad-hoc methods
// (`set_high_performance`, `apply_competitive_tweaks`, `set_high_priority`)
// and every caller re-implemented its own capture/apply/rollback sequence.
// Here, one interface covers every MutationKind, so `Transaction` drives all
// of them through the same six phases and the rollback logic exists once.
//
// Adding a new kind of system change means implementing this interface --
// journaling, ordering, verification and rollback come for free, and cannot
// be accidentally skipped.
#pragma once

#include "zerphyx/core/domain/action_result.hpp"
#include "zerphyx/core/domain/mutation.hpp"

namespace zerphyx::core {

class IMutationAdapter {
public:
    virtual ~IMutationAdapter() = default;

    IMutationAdapter() = default;
    IMutationAdapter(const IMutationAdapter&) = delete;
    IMutationAdapter& operator=(const IMutationAdapter&) = delete;
    IMutationAdapter(IMutationAdapter&&) = delete;
    IMutationAdapter& operator=(IMutationAdapter&&) = delete;

    [[nodiscard]] virtual MutationKind kind() const noexcept = 0;

    // Read the current state into `mutation.before` and set
    // `existed_before`. MUST NOT change anything -- capture runs before the
    // journal is durable, so a write here would be unrecoverable.
    [[nodiscard]] virtual ActionResult capture(Mutation& mutation) = 0;

    // Write `mutation.after` to the system.
    [[nodiscard]] virtual ActionResult apply(const Mutation& mutation) = 0;

    // Read back and confirm the live state matches `mutation.after`.
    [[nodiscard]] virtual ActionResult verify(const Mutation& mutation) = 0;

    // Restore `mutation.before`. When `existed_before` is false this means
    // *deleting* the value, not writing a default.
    [[nodiscard]] virtual ActionResult revert(const Mutation& mutation) = 0;
};

}  // namespace zerphyx::core
