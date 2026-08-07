// Registry value mutations.
//
// The only adapter that writes to HKLM, and the last one implemented for that
// reason. Mutation targets use the form produced by RegistryTweak::target_id():
//
//     HKEY_LOCAL_MACHINE\SOFTWARE\...\Key|ValueName
//
// The '|' separates the key path from the value name, because a value name may
// legally contain backslashes and splitting on the last one would corrupt it.
#pragma once

#include <string>

#include "zerphyx/core/ports/i_mutation_adapter.hpp"

namespace zerphyx::platform {

struct RegistryTarget {
    std::string hive;
    std::string sub_key;
    std::string value_name;
    bool valid{false};
};

// Exposed for testing: target parsing is where a malformed policy entry turns
// into a write against the wrong key.
[[nodiscard]] RegistryTarget parse_registry_target(const std::string& target);

class RegistryAdapter final : public core::IMutationAdapter {
public:
    [[nodiscard]] core::MutationKind kind() const noexcept override {
        return core::MutationKind::RegistryValue;
    }

    [[nodiscard]] core::ActionResult capture(core::Mutation& mutation) override;
    [[nodiscard]] core::ActionResult apply(const core::Mutation& mutation) override;
    [[nodiscard]] core::ActionResult verify(const core::Mutation& mutation) override;
    [[nodiscard]] core::ActionResult revert(const core::Mutation& mutation) override;
};

}  // namespace zerphyx::platform
