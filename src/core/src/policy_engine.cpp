#include "zerphyx/core/services/policy_engine.hpp"

#include <algorithm>
#include <utility>

namespace zerphyx::core {
namespace {

// Windows service start type: 4 = SERVICE_DISABLED, 2 = AUTO_START.
// The numeric value is a platform detail, but it is the value being written,
// so it belongs in the plan. The platform layer maps it to the SCM constant.
constexpr std::uint32_t kServiceDisabled = 4;

// 1 ms, expressed in 100-nanosecond units as the timer APIs use.
constexpr std::uint32_t kHighResolutionTimer100ns = 10000;

}  // namespace

PolicyEngine::PolicyEngine(PolicyTable policy) : policy_{std::move(policy)} {}

std::vector<Mutation> PolicyEngine::plan(const GameProfile& profile) const {
    std::vector<Mutation> plan;

    // 1. Services -- two mutations each, in this order.
    //
    //    Stop first, then disable. Reverting walks backward, so restoration
    //    is [restore start type, restart service] -- which is the only order
    //    that works: a service still marked disabled cannot be started.
    for (const auto& service : profile.disable_services) {
        Mutation stop;
        stop.kind = MutationKind::ServiceRunState;
        stop.target = service;
        stop.after = std::string{"stopped"};
        plan.push_back(std::move(stop));

        Mutation disable;
        disable.kind = MutationKind::ServiceStartType;
        disable.target = service;
        disable.after = kServiceDisabled;
        plan.push_back(std::move(disable));
    }

    // 2. Registry -- fixed-path tweaks only. Per-adapter tweaks carry an
    //    unexpanded "{adapter_guid}" placeholder and are expanded by the
    //    platform layer once it can enumerate adapters with an active IP.
    if (profile.registry_tweaks) {
        for (const auto& tweak : policy_.direct_registry_tweaks()) {
            Mutation mutation;
            mutation.kind = MutationKind::RegistryValue;
            mutation.target = tweak.target_id();
            if (const auto* dword = std::get_if<std::uint32_t>(&tweak.value)) {
                mutation.after = *dword;
            } else {
                mutation.after = std::get<std::string>(tweak.value);
            }
            plan.push_back(std::move(mutation));
        }
    }

    // 3. Power plan
    if (profile.power_plan) {
        Mutation mutation;
        mutation.kind = MutationKind::PowerPlan;
        mutation.target = "active_scheme";
        mutation.after = policy_.power_plan_high_performance();
        plan.push_back(std::move(mutation));
    }

    // 4. Process priority -- the target PID is not known at plan time. It is
    //    filled in by the caller once a game is detected; a plan entry with
    //    an empty target is skipped by the transaction.
    if (profile.process_priority) {
        Mutation mutation;
        mutation.kind = MutationKind::ProcessPriority;
        mutation.target.clear();
        mutation.after = std::string{"high"};
        plan.push_back(std::move(mutation));
    }

    // 5. Timer resolution
    if (profile.high_resolution_timer) {
        Mutation mutation;
        mutation.kind = MutationKind::TimerResolution;
        mutation.target = "system";
        mutation.after = kHighResolutionTimer100ns;
        plan.push_back(std::move(mutation));
    }

    return plan;
}

std::vector<std::string> PolicyEngine::known_game_executables() const {
    std::vector<std::string> executables;
    executables.reserve(policy_.game_processes().size());
    for (const auto& [game, executable] : policy_.game_processes()) {
        executables.push_back(executable);
    }
    std::sort(executables.begin(), executables.end());
    return executables;
}

}  // namespace zerphyx::core
