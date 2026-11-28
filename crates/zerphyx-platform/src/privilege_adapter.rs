//! Token inspection: is this process elevated?
//!
//! Implements the core's [`Privilege`] port. The C++ layer had this as a
//! free function next to the service adapter; the Rust core models it as a
//! port, so it gets its own type.

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use zerphyx_core::Privilege;

/// Reads the elevation of the current process token.
#[derive(Debug, Default, Clone, Copy)]
pub struct PrivilegeAdapter;

impl Privilege for PrivilegeAdapter {
    fn is_elevated(&self) -> bool {
        let mut token = HANDLE::default();
        // SAFETY: GetCurrentProcess returns a pseudo-handle that needs no
        // closing; `token` is a valid out-pointer.
        if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &raw mut token) }.is_err() {
            return false;
        }

        let mut elevation = TOKEN_ELEVATION::default();
        let mut size = 0_u32;
        let Ok(length) = u32::try_from(size_of::<TOKEN_ELEVATION>()) else {
            return false;
        };
        // SAFETY: `token` was opened with TOKEN_QUERY; the buffer is exactly
        // one TOKEN_ELEVATION, which is what TokenElevation writes.
        let queried = unsafe {
            GetTokenInformation(
                token,
                TokenElevation,
                Some((&raw mut elevation).cast()),
                length,
                &raw mut size,
            )
        };
        // SAFETY: `token` came from OpenProcessToken and is closed once.
        let _ = unsafe { CloseHandle(token) };

        // Fails closed: an unreadable token is treated as not elevated.
        queried.is_ok() && elevation.TokenIsElevated != 0
    }
}
