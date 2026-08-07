// Policy data -- pure, no I/O.
//
// The domain defines the *shape* of the policy; loading it from
// policy/policy.toml is the platform layer's job. That separation is what
// lets v1 (Python) and v2 (C++) consume the same table without diverging.
// See MIGRATION.md phase 0.
#pragma once

#include <cstdint>
#include <string>
#include <unordered_map>
#include <unordered_set>
#include <variant>
#include <vector>

namespace zerphyx::core {

// Whether Microsoft documents the tweak. See docs/POLICY_AUDIT.md.
enum class Provenance : std::uint8_t {
    Documented = 0,        // documented for Windows 10/11
    LegacyDocumented = 1,  // documented, but only in older material
    Undocumented = 2,      // no official documentation -- needs a decision
};

// What the tweak actually does. Four of v1's tweaks are documented by
// Microsoft as having no effect; encoding that here keeps the finding
// attached to the data instead of buried in a report.
enum class Effect : std::uint8_t {
    Active = 0,
    NoOp = 1,            // verified: the OS ignores or overrides the value
    RequiresReboot = 2,  // takes effect -- and reverts -- only after a reboot
};

enum class RegistryValueType : std::uint8_t { Dword = 0, Sz = 1 };

struct RegistryTweak {
    std::string hive;
    std::string sub_key;
    std::string value_name;
    std::variant<std::uint32_t, std::string> value;
    RegistryValueType value_type{RegistryValueType::Dword};
    Provenance provenance{Provenance::Undocumented};
    Effect effect{Effect::Active};
    std::string doc;
    std::string note;

    // True when `sub_key` contains "{adapter_guid}" and must be expanded per
    // network adapter. These are applied by a dedicated path -- writing the
    // placeholder literally would create a bogus registry key.
    bool per_adapter{false};

    [[nodiscard]] bool is_documented() const noexcept {
        return provenance != Provenance::Undocumented;
    }
    [[nodiscard]] bool is_effective() const noexcept { return effect != Effect::NoOp; }

    // "HKLM\\Sub\\Key|ValueName" -- stable identity used as a Mutation target
    // and as the journal key.
    [[nodiscard]] std::string target_id() const {
        return hive + "\\" + sub_key + "|" + value_name;
    }
};

class PolicyTable {
public:
    PolicyTable() = default;

    PolicyTable(std::string power_plan_high_performance,
                std::unordered_set<std::string> critical_services,
                std::vector<std::string> competitive_tunable_services,
                std::vector<RegistryTweak> registry_tweaks,
                std::unordered_map<std::string, std::string> game_processes)
        : power_plan_high_performance_{std::move(power_plan_high_performance)},
          critical_services_{std::move(critical_services)},
          competitive_tunable_services_{std::move(competitive_tunable_services)},
          registry_tweaks_{std::move(registry_tweaks)},
          game_processes_{std::move(game_processes)} {}

    [[nodiscard]] const std::string& power_plan_high_performance() const noexcept {
        return power_plan_high_performance_;
    }
    [[nodiscard]] const std::unordered_set<std::string>& critical_services() const noexcept {
        return critical_services_;
    }
    [[nodiscard]] const std::vector<std::string>& competitive_tunable_services() const noexcept {
        return competitive_tunable_services_;
    }
    [[nodiscard]] const std::vector<RegistryTweak>& registry_tweaks() const noexcept {
        return registry_tweaks_;
    }
    [[nodiscard]] const std::unordered_map<std::string, std::string>& game_processes()
        const noexcept {
        return game_processes_;
    }

    // Tweaks with a fixed registry path -- excludes the per-adapter ones.
    [[nodiscard]] std::vector<RegistryTweak> direct_registry_tweaks() const;
    [[nodiscard]] std::vector<RegistryTweak> per_adapter_tweaks() const;
    [[nodiscard]] std::vector<RegistryTweak> undocumented_tweaks() const;
    [[nodiscard]] std::vector<RegistryTweak> ineffective_tweaks() const;

private:
    std::string power_plan_high_performance_;
    std::unordered_set<std::string> critical_services_;
    std::vector<std::string> competitive_tunable_services_;
    std::vector<RegistryTweak> registry_tweaks_;
    std::unordered_map<std::string, std::string> game_processes_;
};

}  // namespace zerphyx::core
