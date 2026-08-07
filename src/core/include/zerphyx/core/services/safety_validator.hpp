// Hardcoded protection rules, enforced before anything becomes durable.
//
// Runs before the journal is written, so a rejected transaction leaves no
// trace and nothing to undo. Fail-closed: any violation aborts.
//
// There is no default-constructed SafetyValidator. In v1 the policy came
// from an infrastructure global and `SafetyValidator()` silently validated
// the real table; once the policy moved out of the domain, that same default
// would have validated *nothing* and approved everything. Construction is
// explicit so no fail-open path exists.
#pragma once

#include <string>
#include <unordered_set>
#include <vector>

#include "zerphyx/core/domain/action_result.hpp"
#include "zerphyx/core/domain/mutation.hpp"
#include "zerphyx/core/domain/policy_table.hpp"

namespace zerphyx::core {

// Registry path fragments that may never be touched, whatever the policy
// file says. Compiled in, not configurable, not plugin-overridable.
[[nodiscard]] const std::vector<std::string>& forbidden_registry_fragments();

class SafetyValidator {
public:
    SafetyValidator(std::unordered_set<std::string> critical_services,
                    std::vector<std::string> competitive_services,
                    std::vector<RegistryTweak> registry_tweaks);

    [[nodiscard]] static SafetyValidator from_policy(const PolicyTable& policy);

    // Static validation of the configured policy: no critical service is
    // marked tunable, no tweak targets a forbidden path.
    [[nodiscard]] ActionResult validate() const;

    // Validation of a concrete planned mutation set, immediately before
    // capture. Catches anything a plugin or profile injected at runtime that
    // the static table could not have shown.
    [[nodiscard]] ActionResult validate_plan(const std::vector<Mutation>& plan) const;

private:
    [[nodiscard]] std::vector<std::string> check_services() const;
    [[nodiscard]] std::vector<std::string> check_registry() const;

    std::unordered_set<std::string> critical_services_;  // lowercased
    std::vector<std::string> competitive_services_;
    std::vector<RegistryTweak> registry_tweaks_;
};

}  // namespace zerphyx::core
