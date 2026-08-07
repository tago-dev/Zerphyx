#include "zerphyx/core/domain/mutation.hpp"
#include "zerphyx/core/domain/policy_table.hpp"

#include <string>
#include <variant>

namespace zerphyx::core {

std::string describe(const MutationValue& value) {
    return std::visit(
        [](const auto& held) -> std::string {
            using T = std::decay_t<decltype(held)>;
            if constexpr (std::is_same_v<T, std::monostate>) {
                return "<absent>";
            } else if constexpr (std::is_same_v<T, std::uint32_t>) {
                return std::to_string(held);
            } else if constexpr (std::is_same_v<T, std::string>) {
                return held;
            } else {
                std::string out{"["};
                for (std::size_t i = 0; i < held.size(); ++i) {
                    if (i != 0) {
                        out += ", ";
                    }
                    out += held[i];
                }
                return out + "]";
            }
        },
        value);
}

namespace {

template <typename Predicate>
[[nodiscard]] std::vector<RegistryTweak> filter(const std::vector<RegistryTweak>& tweaks,
                                                Predicate predicate) {
    std::vector<RegistryTweak> out;
    for (const auto& tweak : tweaks) {
        if (predicate(tweak)) {
            out.push_back(tweak);
        }
    }
    return out;
}

}  // namespace

std::vector<RegistryTweak> PolicyTable::direct_registry_tweaks() const {
    return filter(registry_tweaks_, [](const RegistryTweak& t) { return !t.per_adapter; });
}

std::vector<RegistryTweak> PolicyTable::per_adapter_tweaks() const {
    return filter(registry_tweaks_, [](const RegistryTweak& t) { return t.per_adapter; });
}

std::vector<RegistryTweak> PolicyTable::undocumented_tweaks() const {
    return filter(registry_tweaks_,
                  [](const RegistryTweak& t) { return !t.is_documented(); });
}

std::vector<RegistryTweak> PolicyTable::ineffective_tweaks() const {
    return filter(registry_tweaks_,
                  [](const RegistryTweak& t) { return !t.is_effective(); });
}

}  // namespace zerphyx::core
