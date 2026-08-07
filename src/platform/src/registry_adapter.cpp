#include "zerphyx/platform/registry_adapter.hpp"

#include "zerphyx/platform/win32_util.hpp"

#include <vector>

#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>

namespace zerphyx::platform {
namespace {

using core::ActionResult;

// RAII for HKEY. RegCloseKey on every path, including the error ones.
class RegKey {
public:
    RegKey() = default;

    ~RegKey() {
        if (key_ != nullptr) {
            RegCloseKey(key_);
        }
    }

    RegKey(const RegKey&) = delete;
    RegKey& operator=(const RegKey&) = delete;
    RegKey(RegKey&&) = delete;
    RegKey& operator=(RegKey&&) = delete;

    [[nodiscard]] LSTATUS open(HKEY hive, const std::wstring& sub_key, REGSAM access) {
        return RegOpenKeyExW(hive, sub_key.c_str(), 0, access, &key_);
    }

    [[nodiscard]] LSTATUS create(HKEY hive, const std::wstring& sub_key, REGSAM access) {
        DWORD disposition = 0;
        return RegCreateKeyExW(hive, sub_key.c_str(), 0, nullptr,
                               REG_OPTION_NON_VOLATILE, access, nullptr, &key_,
                               &disposition);
    }

    [[nodiscard]] HKEY get() const noexcept { return key_; }

private:
    HKEY key_{nullptr};
};

[[nodiscard]] HKEY hive_from_name(const std::string& name) {
    if (name == "HKEY_LOCAL_MACHINE" || name == "HKLM") {
        return HKEY_LOCAL_MACHINE;
    }
    if (name == "HKEY_CURRENT_USER" || name == "HKCU") {
        return HKEY_CURRENT_USER;
    }
    // Deliberately no HKEY_CLASSES_ROOT / HKEY_USERS. The policy table has no
    // use for them, and an unknown hive must fail loudly rather than default
    // to something plausible.
    return nullptr;
}

// Reads a value. `exists` distinguishes "absent" from "present and empty" --
// the distinction rollback depends on, since reverting an absent value means
// deleting it rather than writing a default.
[[nodiscard]] bool read_value(HKEY hive, const std::wstring& sub_key,
                              const std::wstring& value_name, core::MutationValue& out,
                              bool& exists) {
    exists = false;
    out = core::MutationValue{};

    RegKey key;
    if (key.open(hive, sub_key, KEY_READ) != ERROR_SUCCESS) {
        // A missing key means a missing value. Not an error: several policy
        // tweaks target keys Windows only creates on demand.
        return true;
    }

    DWORD type = 0;
    DWORD size = 0;
    LSTATUS status =
        RegQueryValueExW(key.get(), value_name.c_str(), nullptr, &type, nullptr, &size);
    if (status == ERROR_FILE_NOT_FOUND) {
        return true;
    }
    if (status != ERROR_SUCCESS) {
        return false;
    }

    if (type == REG_DWORD) {
        DWORD value = 0;
        DWORD value_size = sizeof(value);
        status = RegQueryValueExW(key.get(), value_name.c_str(), nullptr, nullptr,
                                  reinterpret_cast<LPBYTE>(&value), &value_size);
        if (status != ERROR_SUCCESS) {
            return false;
        }
        out = static_cast<std::uint32_t>(value);
        exists = true;
        return true;
    }

    if (type == REG_SZ || type == REG_EXPAND_SZ) {
        std::vector<wchar_t> buffer(size / sizeof(wchar_t) + 1, L'\0');
        DWORD value_size = size;
        status = RegQueryValueExW(key.get(), value_name.c_str(), nullptr, nullptr,
                                  reinterpret_cast<LPBYTE>(buffer.data()), &value_size);
        if (status != ERROR_SUCCESS) {
            return false;
        }
        std::wstring text{buffer.data()};
        out = narrow(text);
        exists = true;
        return true;
    }

    // An unexpected type is a refusal, not a guess. Overwriting a REG_BINARY
    // with a DWORD would be unrecoverable through this journal.
    return false;
}

[[nodiscard]] LSTATUS write_value(HKEY hive, const std::wstring& sub_key,
                                  const std::wstring& value_name,
                                  const core::MutationValue& value) {
    RegKey key;
    const LSTATUS opened = key.create(hive, sub_key, KEY_SET_VALUE);
    if (opened != ERROR_SUCCESS) {
        return opened;
    }

    if (const auto* number = std::get_if<std::uint32_t>(&value)) {
        const DWORD dword = *number;
        return RegSetValueExW(key.get(), value_name.c_str(), 0, REG_DWORD,
                              reinterpret_cast<const BYTE*>(&dword), sizeof(dword));
    }

    if (const auto* text = std::get_if<std::string>(&value)) {
        const std::wstring wide = widen(*text);
        const DWORD bytes = static_cast<DWORD>((wide.size() + 1) * sizeof(wchar_t));
        return RegSetValueExW(key.get(), value_name.c_str(), 0, REG_SZ,
                              reinterpret_cast<const BYTE*>(wide.c_str()), bytes);
    }

    return ERROR_INVALID_PARAMETER;
}

}  // namespace

RegistryTarget parse_registry_target(const std::string& target) {
    RegistryTarget parsed;

    const std::size_t pipe = target.rfind('|');
    if (pipe == std::string::npos || pipe == 0 || pipe + 1 >= target.size()) {
        return parsed;
    }

    const std::string path = target.substr(0, pipe);
    parsed.value_name = target.substr(pipe + 1);

    const std::size_t slash = path.find('\\');
    if (slash == std::string::npos || slash == 0 || slash + 1 >= path.size()) {
        return parsed;
    }

    parsed.hive = path.substr(0, slash);
    parsed.sub_key = path.substr(slash + 1);
    parsed.valid = hive_from_name(parsed.hive) != nullptr && !parsed.sub_key.empty();
    return parsed;
}

ActionResult RegistryAdapter::capture(core::Mutation& mutation) {
    const RegistryTarget target = parse_registry_target(mutation.target);
    if (!target.valid) {
        return ActionResult::fail("registry_capture",
                                  "malformed target '" + mutation.target + "'");
    }

    core::MutationValue before;
    bool exists = false;
    if (!read_value(hive_from_name(target.hive), widen(target.sub_key),
                    widen(target.value_name), before, exists)) {
        return ActionResult::fail("registry_capture",
                                  "could not read " + mutation.target + ": " +
                                      last_error_text());
    }

    mutation.before = before;
    mutation.existed_before = exists;

    return ActionResult::ok("registry_capture",
                            exists ? mutation.target + " = " + core::describe(before)
                                   : mutation.target + " does not exist");
}

ActionResult RegistryAdapter::apply(const core::Mutation& mutation) {
    const RegistryTarget target = parse_registry_target(mutation.target);
    if (!target.valid) {
        return ActionResult::fail("registry_apply",
                                  "malformed target '" + mutation.target + "'");
    }

    const LSTATUS status = write_value(hive_from_name(target.hive), widen(target.sub_key),
                                       widen(target.value_name), mutation.after);
    if (status != ERROR_SUCCESS) {
        return ActionResult::fail("registry_apply",
                                  "could not write " + mutation.target + ": " +
                                      win32_error_text(static_cast<unsigned long>(status)));
    }

    return ActionResult::ok("registry_apply",
                            mutation.target + " = " + core::describe(mutation.after))
        .with_new(core::describe(mutation.after));
}

ActionResult RegistryAdapter::verify(const core::Mutation& mutation) {
    const RegistryTarget target = parse_registry_target(mutation.target);
    if (!target.valid) {
        return ActionResult::fail("registry_verify", "malformed target");
    }

    core::MutationValue actual;
    bool exists = false;
    if (!read_value(hive_from_name(target.hive), widen(target.sub_key),
                    widen(target.value_name), actual, exists)) {
        return ActionResult::fail("registry_verify",
                                  "could not read back " + mutation.target);
    }

    if (!exists || actual != mutation.after) {
        return ActionResult::fail("registry_verify",
                                  mutation.target + " reads back as " +
                                      core::describe(actual) + ", expected " +
                                      core::describe(mutation.after));
    }
    return ActionResult::ok("registry_verify", mutation.target + " confirmed");
}

ActionResult RegistryAdapter::revert(const core::Mutation& mutation) {
    const RegistryTarget target = parse_registry_target(mutation.target);
    if (!target.valid) {
        return ActionResult::fail("registry_revert", "malformed target");
    }

    HKEY hive = hive_from_name(target.hive);
    const std::wstring sub_key = widen(target.sub_key);
    const std::wstring value_name = widen(target.value_name);

    // The distinction the whole rollback model rests on. If the value did not
    // exist before, restoring means DELETING it -- writing a plausible default
    // instead would leave debris that looks like a successful rollback.
    if (!mutation.existed_before) {
        RegKey key;
        if (key.open(hive, sub_key, KEY_SET_VALUE) != ERROR_SUCCESS) {
            // Key is gone, so the value is too. Already in the desired state.
            return ActionResult::ok("registry_revert",
                                    mutation.target + " key absent; nothing to remove")
                .with_new("absent");
        }

        const LSTATUS status = RegDeleteValueW(key.get(), value_name.c_str());
        if (status != ERROR_SUCCESS && status != ERROR_FILE_NOT_FOUND) {
            return ActionResult::fail(
                "registry_revert",
                "could not delete " + mutation.target + ": " +
                    win32_error_text(static_cast<unsigned long>(status)));
        }
        return ActionResult::ok("registry_revert", mutation.target + " removed")
            .with_new("absent");
    }

    const LSTATUS status = write_value(hive, sub_key, value_name, mutation.before);
    if (status != ERROR_SUCCESS) {
        return ActionResult::fail("registry_revert",
                                  "could not restore " + mutation.target + ": " +
                                      win32_error_text(static_cast<unsigned long>(status)));
    }
    return ActionResult::ok("registry_revert",
                            mutation.target + " restored to " +
                                core::describe(mutation.before))
        .with_new(core::describe(mutation.before));
}

}  // namespace zerphyx::platform
