// Power scheme mutations via the Power Management API.
//
// v1 shelled out to `powercfg /getactivescheme` and regex-scraped stdout for
// a GUID. That meant a process spawn per read, a dependency on the tool being
// present and on its output being localized the way the regex expected.
// PowerGetActiveScheme returns the GUID as a GUID.
#pragma once

#include <string>

#include "zerphyx/core/ports/i_mutation_adapter.hpp"

namespace zerphyx::platform {

class PowerAdapter final : public core::IMutationAdapter {
public:
    [[nodiscard]] core::MutationKind kind() const noexcept override {
        return core::MutationKind::PowerPlan;
    }

    [[nodiscard]] core::ActionResult capture(core::Mutation& mutation) override;
    [[nodiscard]] core::ActionResult apply(const core::Mutation& mutation) override;
    [[nodiscard]] core::ActionResult verify(const core::Mutation& mutation) override;
    [[nodiscard]] core::ActionResult revert(const core::Mutation& mutation) override;

    // Exposed for the platform test tier.
    [[nodiscard]] static std::string active_scheme_guid();
    [[nodiscard]] static bool set_active_scheme(const std::string& guid);
};

}  // namespace zerphyx::platform
