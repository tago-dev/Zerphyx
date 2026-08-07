// System timer resolution.
//
// ------------------------------------------------------------------------
// Deliberate deviation from ARCHITECTURE.md
// ------------------------------------------------------------------------
// The architecture doc specified `NtSetTimerResolution`. That function is
// **undocumented** -- it lives in ntdll with no Microsoft contract, and its
// behaviour has changed between Windows releases.
//
// Zerphyx's stated rule is "never apply undocumented system modifications"
// (SECURITY.md), and docs/POLICY_AUDIT.md already dropped a registry tweak
// for exactly this reason. Using an undocumented ntdll export for the timer
// while rejecting an undocumented registry value would be incoherent.
//
// So this uses `timeBeginPeriod` / `timeEndPeriod` (winmm, documented).
//
// One consequence worth knowing: since Windows 10 2004, a timer period
// request is **process-scoped**, not global. That is a feature here -- if the
// service dies, Windows reclaims the request automatically, so this is the
// one mutation that self-heals on crash and needs no journal replay.
#pragma once

#include <cstdint>

#include "zerphyx/core/ports/i_mutation_adapter.hpp"

namespace zerphyx::platform {

class TimerAdapter final : public core::IMutationAdapter {
public:
    ~TimerAdapter() override;

    TimerAdapter() = default;
    TimerAdapter(const TimerAdapter&) = delete;
    TimerAdapter& operator=(const TimerAdapter&) = delete;
    TimerAdapter(TimerAdapter&&) = delete;
    TimerAdapter& operator=(TimerAdapter&&) = delete;

    [[nodiscard]] core::MutationKind kind() const noexcept override {
        return core::MutationKind::TimerResolution;
    }

    [[nodiscard]] core::ActionResult capture(core::Mutation& mutation) override;
    [[nodiscard]] core::ActionResult apply(const core::Mutation& mutation) override;
    [[nodiscard]] core::ActionResult verify(const core::Mutation& mutation) override;
    [[nodiscard]] core::ActionResult revert(const core::Mutation& mutation) override;

    // Smallest period the device supports, in milliseconds. 0 if unavailable.
    [[nodiscard]] static std::uint32_t minimum_period_ms();

private:
    // The period currently held by this process, in ms. 0 means none.
    std::uint32_t held_period_ms_{0};
};

}  // namespace zerphyx::platform
