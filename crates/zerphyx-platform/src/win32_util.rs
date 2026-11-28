//! Small helpers shared by the adapters.

use windows::core::HRESULT;

/// Formats a Win32 error code as `"Message (0xHHHHHHHH)"`.
///
/// Always returns something printable, even for codes the system has no text
/// for -- a rollback failure report with a blank reason is useless.
#[must_use]
pub fn win32_error_text(code: u32) -> String {
    let message = HRESULT::from_win32(code).message();
    let message = message.trim_end_matches(['\r', '\n', ' ']);
    let message = if message.is_empty() {
        "unknown error"
    } else {
        message
    };
    format!("{message} (0x{code:08X})")
}

/// Formats an [`std::io::Error`] the same way when it carries an OS code,
/// so journal and adapter failures read alike in the log.
#[must_use]
pub fn io_error_text(error: &std::io::Error) -> String {
    match error.raw_os_error() {
        // OS error codes on Windows are DWORDs carried in an i32; the bit
        // pattern is what FormatMessage expects.
        Some(code) => win32_error_text(code.cast_unsigned()),
        None => error.to_string(),
    }
}

/// Formats a `windows` crate error as `"Message (0xHHHHHHHH)"`, with the
/// HRESULT the API failed with.
#[must_use]
pub fn windows_error_text(error: &windows::core::Error) -> String {
    let message = error.message();
    let message = message.trim_end_matches(['\r', '\n', ' ']);
    let message = if message.is_empty() {
        "unknown error"
    } else {
        message
    };
    format!("{message} (0x{:08X})", error.code().0.cast_unsigned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_codes_carry_text_and_hex() {
        // ERROR_FILE_NOT_FOUND. The text is localized, so only its presence
        // and the code are asserted.
        let text = win32_error_text(2);
        assert!(text.ends_with("(0x00000002)"), "{text}");
        assert!(text.len() > "(0x00000002)".len() + 1, "{text}");
        assert!(!text.contains('\n'));
    }

    #[test]
    fn unknown_codes_still_print() {
        let text = win32_error_text(0x2000_FFFF);
        assert!(text.ends_with("(0x2000FFFF)"), "{text}");
        assert!(!text.starts_with(' '));
    }
}
