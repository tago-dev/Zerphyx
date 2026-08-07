// Small Win32 helpers shared by the adapters.
#pragma once

#include <string>

namespace zerphyx::platform {

// Formats a Win32 error code as "Message (0xHHHHHHHH)". Always returns
// something printable, even for codes the system has no text for -- a
// rollback failure report with a blank reason is useless.
[[nodiscard]] std::string win32_error_text(unsigned long code);

// Convenience: formats GetLastError().
[[nodiscard]] std::string last_error_text();

// UTF-8 <-> UTF-16 at the Win32 boundary. The core never sees a wide string.
[[nodiscard]] std::wstring widen(const std::string& utf8);
[[nodiscard]] std::string narrow(const std::wstring& utf16);

}  // namespace zerphyx::platform
