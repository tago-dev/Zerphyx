// The single unit of system change.
//
// Every change Zerphyx makes -- power plan, registry, service, priority,
// timer -- is a Mutation. There is no other path. Code that mutates the
// system without producing one cannot be journaled and cannot be rolled
// back after a crash, so it does not ship. See CONTRIBUTING.md.
#pragma once

#include <cstdint>
#include <string>
#include <variant>
#include <vector>

namespace zerphyx::core {

enum class MutationKind : std::uint16_t {
    PowerPlan = 1,
    RegistryValue = 2,
    ServiceStartType = 3,
    ProcessPriority = 4,
    TimerResolution = 5,

    // Stopping a service and changing its start type are two different
    // changes with two different pre-states, so they are two mutations.
    //
    // Packing both into one (a {start_type, was_running} tuple) was the
    // obvious shortcut and the wrong one: it would need a stringly-typed
    // value, and it would hide the fact that changing only the start type
    // leaves a running service running -- an "optimization" the UI reports
    // as applied but which does nothing until the next reboot.
    ServiceRunState = 6,
};

// Highest valid enumerator. The journal decoder validates against this, so
// adding a kind without updating it makes old journals reject new records
// rather than silently misread them.
inline constexpr std::uint16_t kMaxMutationKind = 6;

// Values cross the port boundary as this variant -- never as HKEY, DWORD or
// any other Win32 type. That constraint is what keeps the core compiling on
// Linux, which is how we prove it is genuinely platform-free.
//
// `monostate` means "absent": the registry value did not exist before, the
// service had no configured start type. It is distinct from an empty string.
using MutationValue = std::variant<
    std::monostate,
    std::uint32_t,
    std::string,
    std::vector<std::string>>;

enum class MutationStatus : std::uint16_t {
    Planned = 0,   // intent decided, `before` not yet read
    Captured = 1,  // `before` read from the live system; nothing changed yet
    Applied = 2,   // written to the system
    Verified = 3,  // read back and matches `after`
    Reverted = 4,  // rolled back to `before`
    Failed = 5,    // apply or verify failed
};

[[nodiscard]] constexpr const char* to_string(MutationKind kind) noexcept {
    switch (kind) {
        case MutationKind::PowerPlan:        return "power_plan";
        case MutationKind::RegistryValue:    return "registry_value";
        case MutationKind::ServiceStartType: return "service_start_type";
        case MutationKind::ProcessPriority:  return "process_priority";
        case MutationKind::TimerResolution:  return "timer_resolution";
        case MutationKind::ServiceRunState:  return "service_run_state";
    }
    return "unknown";
}

[[nodiscard]] constexpr const char* to_string(MutationStatus status) noexcept {
    switch (status) {
        case MutationStatus::Planned:  return "planned";
        case MutationStatus::Captured: return "captured";
        case MutationStatus::Applied:  return "applied";
        case MutationStatus::Verified: return "verified";
        case MutationStatus::Reverted: return "reverted";
        case MutationStatus::Failed:   return "failed";
    }
    return "unknown";
}

[[nodiscard]] std::string describe(const MutationValue& value);

struct Mutation {
    MutationKind kind{};

    // UTF-8. Power plan GUID, "HKLM\\...\\ValueName", service name, or PID.
    // The platform layer converts to UTF-16 at the Win32 boundary; the core
    // never sees a wide string.
    std::string target;

    MutationValue before{};  // captured pre-state -- never assumed
    MutationValue after{};   // intended post-state

    // Distinguishes "restore to X" from "delete". Reverting a value that did
    // not exist means removing it, not writing a default -- getting this
    // wrong leaves debris that looks like a successful rollback.
    bool existed_before{false};

    MutationStatus status{MutationStatus::Planned};

    [[nodiscard]] bool is_applied() const noexcept {
        return status == MutationStatus::Applied || status == MutationStatus::Verified;
    }

    // True when this mutation might be live on the machine right now.
    //
    // Recovery must use this rather than `is_applied()`. The status mark is
    // written to the journal AFTER the change lands, so there is always a
    // window where the system has been modified but the journal still says
    // Captured. A crash inside that window is not rare -- it is one boundary
    // out of every four in a plan.
    //
    // Being pessimistic is free: `before` has been durable since append_all,
    // so reverting a mutation that never landed just writes back the value
    // that is already there. Being optimistic loses the change forever.
    [[nodiscard]] bool may_be_live() const noexcept {
        return status != MutationStatus::Planned && status != MutationStatus::Reverted;
    }

    // True when applying would not change anything. The policy engine still
    // emits these so the journal records that the state was inspected.
    [[nodiscard]] bool is_noop() const noexcept {
        return status != MutationStatus::Planned && existed_before && before == after;
    }
};

}  // namespace zerphyx::core
