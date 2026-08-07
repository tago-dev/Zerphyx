#include "zerphyx/platform/power_adapter.hpp"

#include <array>
#include <cstdio>

#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>

#include <powrprof.h>

namespace zerphyx::platform {
namespace {

using core::ActionResult;

[[nodiscard]] std::string guid_to_string(const GUID& guid) {
    std::array<char, 40> buffer{};
    std::snprintf(buffer.data(), buffer.size(),
                  "%08lx-%04hx-%04hx-%02hhx%02hhx-%02hhx%02hhx%02hhx%02hhx%02hhx%02hhx",
                  guid.Data1, guid.Data2, guid.Data3, guid.Data4[0], guid.Data4[1],
                  guid.Data4[2], guid.Data4[3], guid.Data4[4], guid.Data4[5],
                  guid.Data4[6], guid.Data4[7]);
    return std::string{buffer.data()};
}

[[nodiscard]] bool hex_nibble(char ch, std::uint8_t& out) {
    if (ch >= '0' && ch <= '9') {
        out = static_cast<std::uint8_t>(ch - '0');
    } else if (ch >= 'a' && ch <= 'f') {
        out = static_cast<std::uint8_t>(ch - 'a' + 10);
    } else if (ch >= 'A' && ch <= 'F') {
        out = static_cast<std::uint8_t>(ch - 'A' + 10);
    } else {
        return false;
    }
    return true;
}

// Reads `digits` hex characters starting at `offset`. Hand-rolled rather than
// sscanf: MSVC deprecates sscanf, and silencing that with
// _CRT_SECURE_NO_WARNINGS would disable a whole class of warnings we want.
// This also validates strictly -- sscanf would happily accept a short GUID.
[[nodiscard]] bool read_hex(const std::string& text, std::size_t offset, int digits,
                            std::uint64_t& out) {
    out = 0;
    for (int i = 0; i < digits; ++i) {
        std::uint8_t nibble = 0;
        if (!hex_nibble(text[offset + static_cast<std::size_t>(i)], nibble)) {
            return false;
        }
        out = (out << 4U) | nibble;
    }
    return true;
}

[[nodiscard]] bool string_to_guid(const std::string& text, GUID& out) {
    // Exactly 8-4-4-4-12 with dashes. Anything else is rejected outright.
    if (text.size() != 36) {
        return false;
    }
    if (text[8] != '-' || text[13] != '-' || text[18] != '-' || text[23] != '-') {
        return false;
    }

    std::uint64_t data1 = 0;
    std::uint64_t data2 = 0;
    std::uint64_t data3 = 0;
    if (!read_hex(text, 0, 8, data1) || !read_hex(text, 9, 4, data2) ||
        !read_hex(text, 14, 4, data3)) {
        return false;
    }

    std::array<std::uint8_t, 8> data4{};
    // Bytes 0-1 come from the fourth group, bytes 2-7 from the fifth.
    constexpr std::array<std::size_t, 8> offsets{19, 21, 24, 26, 28, 30, 32, 34};
    for (std::size_t i = 0; i < offsets.size(); ++i) {
        std::uint64_t byte = 0;
        if (!read_hex(text, offsets[i], 2, byte)) {
            return false;
        }
        data4[i] = static_cast<std::uint8_t>(byte);
    }

    out.Data1 = static_cast<unsigned long>(data1);
    out.Data2 = static_cast<unsigned short>(data2);
    out.Data3 = static_cast<unsigned short>(data3);
    for (std::size_t i = 0; i < data4.size(); ++i) {
        out.Data4[i] = data4[i];
    }
    return true;
}

// Power scheme GUIDs are case-insensitive; comparing them as raw strings
// would report a spurious mismatch during verify.
[[nodiscard]] bool same_guid(const std::string& a, const std::string& b) {
    if (a.size() != b.size()) {
        return false;
    }
    for (std::size_t i = 0; i < a.size(); ++i) {
        const char lhs = (a[i] >= 'A' && a[i] <= 'Z') ? static_cast<char>(a[i] + 32) : a[i];
        const char rhs = (b[i] >= 'A' && b[i] <= 'Z') ? static_cast<char>(b[i] + 32) : b[i];
        if (lhs != rhs) {
            return false;
        }
    }
    return true;
}

[[nodiscard]] std::string target_guid(const core::Mutation& mutation) {
    if (const auto* text = std::get_if<std::string>(&mutation.after)) {
        return *text;
    }
    return {};
}

}  // namespace

std::string PowerAdapter::active_scheme_guid() {
    GUID* active = nullptr;
    if (PowerGetActiveScheme(nullptr, &active) != ERROR_SUCCESS || active == nullptr) {
        return {};
    }
    const std::string guid = guid_to_string(*active);
    LocalFree(active);
    return guid;
}

bool PowerAdapter::set_active_scheme(const std::string& guid) {
    GUID parsed{};
    if (!string_to_guid(guid, parsed)) {
        return false;
    }
    return PowerSetActiveScheme(nullptr, &parsed) == ERROR_SUCCESS;
}

ActionResult PowerAdapter::capture(core::Mutation& mutation) {
    const std::string active = active_scheme_guid();
    if (active.empty()) {
        return ActionResult::fail("power_capture", "PowerGetActiveScheme failed");
    }

    // A power scheme always exists, so `before` is never absent.
    mutation.before = active;
    mutation.existed_before = true;
    return ActionResult::ok("power_capture", "active scheme is " + active)
        .with_original(active);
}

ActionResult PowerAdapter::apply(const core::Mutation& mutation) {
    const std::string wanted = target_guid(mutation);
    if (wanted.empty()) {
        return ActionResult::fail("power_apply", "mutation carries no target GUID");
    }

    if (!set_active_scheme(wanted)) {
        return ActionResult::fail("power_apply",
                                  "PowerSetActiveScheme failed for " + wanted);
    }
    return ActionResult::ok("power_apply", "active scheme set to " + wanted)
        .with_new(wanted);
}

ActionResult PowerAdapter::verify(const core::Mutation& mutation) {
    const std::string wanted = target_guid(mutation);
    const std::string actual = active_scheme_guid();

    if (actual.empty()) {
        return ActionResult::fail("power_verify", "PowerGetActiveScheme failed");
    }
    if (!same_guid(actual, wanted)) {
        return ActionResult::fail("power_verify",
                                  "expected " + wanted + " but active scheme is " + actual);
    }
    return ActionResult::ok("power_verify", "active scheme confirmed");
}

ActionResult PowerAdapter::revert(const core::Mutation& mutation) {
    const auto* previous = std::get_if<std::string>(&mutation.before);
    if (previous == nullptr || previous->empty()) {
        // Nothing captured means nothing to restore. Reporting success here
        // would hide the fact that the machine is still on the applied scheme.
        return ActionResult::fail("power_revert",
                                  "no captured power scheme to restore");
    }

    if (!set_active_scheme(*previous)) {
        return ActionResult::fail("power_revert",
                                  "PowerSetActiveScheme failed restoring " + *previous);
    }
    return ActionResult::ok("power_revert", "active scheme restored to " + *previous)
        .with_new(*previous);
}

}  // namespace zerphyx::platform
