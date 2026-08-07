#include "zerphyx/core/services/safety_validator.hpp"

#include <algorithm>
#include <cctype>
#include <string>
#include <utility>

namespace zerphyx::core {
namespace {

[[nodiscard]] std::string to_lower(std::string value) {
    std::transform(value.begin(), value.end(), value.begin(), [](unsigned char ch) {
        return static_cast<char>(std::tolower(ch));
    });
    return value;
}

[[nodiscard]] std::string join(const std::vector<std::string>& parts,
                               const std::string& separator) {
    std::string out;
    for (std::size_t i = 0; i < parts.size(); ++i) {
        if (i != 0) {
            out += separator;
        }
        out += parts[i];
    }
    return out;
}

}  // namespace

const std::vector<std::string>& forbidden_registry_fragments() {
    // Lowercased for case-insensitive substring matching.
    static const std::vector<std::string> fragments{
        "bcd",                    // boot configuration
        "windows defender",
        "windefend",
        "securityhealthservice",
        "easyanticheat",
        "beservice",
        "battleye",
        "secureboot",
        "\\boot\\",
    };
    return fragments;
}

SafetyValidator::SafetyValidator(std::unordered_set<std::string> critical_services,
                                 std::vector<std::string> competitive_services,
                                 std::vector<RegistryTweak> registry_tweaks)
    : competitive_services_{std::move(competitive_services)},
      registry_tweaks_{std::move(registry_tweaks)} {
    critical_services_.reserve(critical_services.size());
    for (const auto& service : critical_services) {
        critical_services_.insert(to_lower(service));
    }
}

SafetyValidator SafetyValidator::from_policy(const PolicyTable& policy) {
    return SafetyValidator{policy.critical_services(),
                           policy.competitive_tunable_services(),
                           policy.registry_tweaks()};
}

std::vector<std::string> SafetyValidator::check_services() const {
    std::vector<std::string> violations;
    for (const auto& service : competitive_services_) {
        if (critical_services_.contains(to_lower(service))) {
            violations.push_back("service '" + service +
                                 "' is marked critical and cannot be tuned");
        }
    }
    return violations;
}

std::vector<std::string> SafetyValidator::check_registry() const {
    std::vector<std::string> violations;
    for (const auto& tweak : registry_tweaks_) {
        const std::string target = to_lower(tweak.sub_key + "\\" + tweak.value_name);
        for (const auto& fragment : forbidden_registry_fragments()) {
            if (target.find(fragment) != std::string::npos) {
                violations.push_back("registry tweak '" + tweak.sub_key + "\\" +
                                     tweak.value_name +
                                     "' matches forbidden fragment '" + fragment + "'");
                break;
            }
        }
    }
    return violations;
}

ActionResult SafetyValidator::validate() const {
    std::vector<std::string> violations = check_services();
    const std::vector<std::string> registry_violations = check_registry();
    violations.insert(violations.end(), registry_violations.begin(),
                      registry_violations.end());

    if (!violations.empty()) {
        return ActionResult::fail("safety_check",
                                  "Safety violations: " + join(violations, "; "));
    }
    return ActionResult::ok("safety_check", "Safety validation passed");
}

ActionResult SafetyValidator::validate_plan(const std::vector<Mutation>& plan) const {
    std::vector<std::string> violations;

    for (const auto& mutation : plan) {
        const std::string target = to_lower(mutation.target);

        // Both service mutation kinds, not just the start type. Stopping a
        // critical service is every bit as dangerous as disabling it, and
        // checking only one of them would leave the other unguarded.
        const bool targets_service = mutation.kind == MutationKind::ServiceStartType ||
                                     mutation.kind == MutationKind::ServiceRunState;
        if (targets_service && critical_services_.contains(target)) {
            violations.push_back("planned mutation (" +
                                 std::string{to_string(mutation.kind)} +
                                 ") targets critical service '" + mutation.target + "'");
            continue;
        }

        if (mutation.kind == MutationKind::RegistryValue) {
            for (const auto& fragment : forbidden_registry_fragments()) {
                if (target.find(fragment) != std::string::npos) {
                    violations.push_back("planned registry mutation '" + mutation.target +
                                         "' matches forbidden fragment '" + fragment + "'");
                    break;
                }
            }
        }
    }

    if (!violations.empty()) {
        return ActionResult::fail("safety_check_plan",
                                  "Safety violations: " + join(violations, "; "));
    }
    return ActionResult::ok("safety_check_plan",
                            "Planned mutations passed safety validation");
}

}  // namespace zerphyx::core
