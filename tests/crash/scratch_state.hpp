// The live system state the crash tier mutates, and how to read it back.
//
// Shared by the harness (which crashes) and the driver (which judges), so
// "baseline" has exactly one definition. If these drifted apart the gate
// would compare the harness's idea of the world against the driver's and
// pass for the wrong reason.
//
// Everything here is read with raw Win32, deliberately NOT through the
// adapters under test. An adapter that both writes and reads a value wrongly
// in the same way would verify itself as correct; an independent reader
// cannot be fooled that way.
#pragma once

#include <string>
#include <vector>

#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>

#include "zerphyx/platform/win32_util.hpp"

namespace zerphyx::crash {

// HKCU, not HKLM. The gate must run without administrator rights, and it must
// never be able to damage a real machine if someone runs it outside a VM.
inline constexpr const wchar_t* kScratchSubKey = L"Software\\Zerphyx\\CrashHarness";
inline constexpr const char* kScratchKeyPath =
    "HKEY_CURRENT_USER\\Software\\Zerphyx\\CrashHarness";

// Three registry mutations, chosen to cover the three revert paths that
// behave differently: restore a number, restore a string, and delete a value
// that did not exist before.
[[nodiscard]] inline std::string existing_dword_target() {
    return std::string{kScratchKeyPath} + "|ExistingDword";
}
[[nodiscard]] inline std::string existing_text_target() {
    return std::string{kScratchKeyPath} + "|ExistingText";
}
[[nodiscard]] inline std::string absent_target() {
    return std::string{kScratchKeyPath} + "|AbsentValue";
}

inline constexpr std::uint32_t kBaselineDword = 20;
inline constexpr const wchar_t* kBaselineText = L"baseline";

namespace detail {

[[nodiscard]] inline std::string read_registry(const wchar_t* value_name) {
    HKEY key = nullptr;
    if (RegOpenKeyExW(HKEY_CURRENT_USER, kScratchSubKey, 0, KEY_READ, &key) !=
        ERROR_SUCCESS) {
        return "no-key";
    }

    DWORD type = 0;
    DWORD size = 0;
    LSTATUS status = RegQueryValueExW(key, value_name, nullptr, &type, nullptr, &size);
    if (status == ERROR_FILE_NOT_FOUND) {
        RegCloseKey(key);
        return "absent";
    }
    if (status != ERROR_SUCCESS) {
        RegCloseKey(key);
        return "unreadable";
    }

    std::string rendered = "unexpected-type";
    if (type == REG_DWORD) {
        DWORD value = 0;
        DWORD value_size = sizeof(value);
        if (RegQueryValueExW(key, value_name, nullptr, nullptr,
                             reinterpret_cast<LPBYTE>(&value), &value_size) ==
            ERROR_SUCCESS) {
            rendered = "dword:" + std::to_string(value);
        }
    } else if (type == REG_SZ) {
        std::vector<wchar_t> buffer(size / sizeof(wchar_t) + 1, L'\0');
        DWORD value_size = size;
        if (RegQueryValueExW(key, value_name, nullptr, nullptr,
                             reinterpret_cast<LPBYTE>(buffer.data()), &value_size) ==
            ERROR_SUCCESS) {
            rendered = "sz:" + platform::narrow(std::wstring{buffer.data()});
        }
    }

    RegCloseKey(key);
    return rendered;
}

[[nodiscard]] inline std::string read_priority(unsigned long pid) {
    const HANDLE process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, pid);
    if (process == nullptr) {
        return "no-process";
    }
    const DWORD priority = GetPriorityClass(process);
    CloseHandle(process);
    return priority == 0 ? "unreadable" : std::to_string(priority);
}

}  // namespace detail

// A canonical, comparable rendering of every piece of state the harness can
// touch. Equality of two probes IS the gate's definition of "bit-identical".
[[nodiscard]] inline std::string probe(unsigned long priority_pid) {
    return std::string{"ExistingDword="} + detail::read_registry(L"ExistingDword") +
           "\nExistingText=" + detail::read_registry(L"ExistingText") +
           "\nAbsentValue=" + detail::read_registry(L"AbsentValue") +
           "\nPriority=" + detail::read_priority(priority_pid) + "\n";
}

// Puts the scratch state back to baseline. Called before every single
// iteration of the sweep, so each kill point starts from the same world.
inline bool reset_baseline(unsigned long priority_pid) {
    HKEY key = nullptr;
    DWORD disposition = 0;
    if (RegCreateKeyExW(HKEY_CURRENT_USER, kScratchSubKey, 0, nullptr,
                        REG_OPTION_NON_VOLATILE, KEY_SET_VALUE | KEY_QUERY_VALUE, nullptr,
                        &key, &disposition) != ERROR_SUCCESS) {
        return false;
    }

    const DWORD dword = kBaselineDword;
    bool ok = RegSetValueExW(key, L"ExistingDword", 0, REG_DWORD,
                             reinterpret_cast<const BYTE*>(&dword),
                             sizeof(dword)) == ERROR_SUCCESS;

    const std::wstring text{kBaselineText};
    ok = ok && RegSetValueExW(key, L"ExistingText", 0, REG_SZ,
                              reinterpret_cast<const BYTE*>(text.c_str()),
                              static_cast<DWORD>((text.size() + 1) * sizeof(wchar_t))) ==
                   ERROR_SUCCESS;

    const LSTATUS deleted = RegDeleteValueW(key, L"AbsentValue");
    ok = ok && (deleted == ERROR_SUCCESS || deleted == ERROR_FILE_NOT_FOUND);

    RegCloseKey(key);

    if (priority_pid != 0) {
        const HANDLE process = OpenProcess(PROCESS_SET_INFORMATION, FALSE, priority_pid);
        if (process == nullptr) {
            return false;
        }
        ok = ok && SetPriorityClass(process, NORMAL_PRIORITY_CLASS) != 0;
        CloseHandle(process);
    }
    return ok;
}

inline void remove_scratch_key() {
    RegDeleteKeyExW(HKEY_CURRENT_USER, kScratchSubKey, 0, 0);
}

}  // namespace zerphyx::crash
