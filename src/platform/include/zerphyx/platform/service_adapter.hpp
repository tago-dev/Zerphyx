// Windows service mutations, via the Service Control Manager.
//
// Two adapters because they are two mutation kinds:
//
//   ServiceStartTypeAdapter  -- what the service does at next boot
//   ServiceRunStateAdapter   -- whether it is running right now
//
// Changing only the start type leaves a running service running, so the
// optimization would have no effect until reboot. Changing only the run
// state lets Windows restart it. Both are needed, and journaling them
// separately is what lets each be reverted independently.
//
// Everything here requires administrator rights; the service host runs as
// LocalSystem. In the test tier these are skipped when not elevated.
#pragma once

#include <cstdint>
#include <string>

#include "zerphyx/core/ports/i_mutation_adapter.hpp"

namespace zerphyx::platform {

// Documented SCM start types.
inline constexpr std::uint32_t kServiceAutoStart = 2;
inline constexpr std::uint32_t kServiceDemandStart = 3;
inline constexpr std::uint32_t kServiceDisabled = 4;

[[nodiscard]] bool running_as_administrator();

class ServiceStartTypeAdapter final : public core::IMutationAdapter {
public:
    [[nodiscard]] core::MutationKind kind() const noexcept override {
        return core::MutationKind::ServiceStartType;
    }

    [[nodiscard]] core::ActionResult capture(core::Mutation& mutation) override;
    [[nodiscard]] core::ActionResult apply(const core::Mutation& mutation) override;
    [[nodiscard]] core::ActionResult verify(const core::Mutation& mutation) override;
    [[nodiscard]] core::ActionResult revert(const core::Mutation& mutation) override;
};

class ServiceRunStateAdapter final : public core::IMutationAdapter {
public:
    [[nodiscard]] core::MutationKind kind() const noexcept override {
        return core::MutationKind::ServiceRunState;
    }

    [[nodiscard]] core::ActionResult capture(core::Mutation& mutation) override;
    [[nodiscard]] core::ActionResult apply(const core::Mutation& mutation) override;
    [[nodiscard]] core::ActionResult verify(const core::Mutation& mutation) override;
    [[nodiscard]] core::ActionResult revert(const core::Mutation& mutation) override;
};

}  // namespace zerphyx::platform
