//! Shared definitions for the crash gate (MIGRATION.md, phase R2 exit).
//!
//! The harness binary (which crashes) and the driver test (which judges)
//! both use this module, so "baseline" has exactly one definition. If the two
//! drifted apart the gate would compare the harness's idea of the world
//! against the driver's and pass for the wrong reason.
//!
//! Everything is read with raw Win32, deliberately NOT through the adapters
//! under test: an adapter that writes and reads a value wrong in the same way
//! would verify itself; an independent reader cannot be fooled that way.
//!
//! By default only HKCU, a scratch directory and a child process are
//! touched: the gate needs no administrator rights and cannot damage a real
//! machine. With `--features platform-tests` it also stops, disables and
//! restores a throwaway service it registers itself (`service`), which needs
//! an elevated shell.

#[cfg(windows)]
pub mod scratch;
#[cfg(windows)]
pub mod service;

/// The harness's exit code when it was killed on purpose. Distinctive, so an
/// injected crash cannot be mistaken for a panic, an access violation or a
/// clean exit.
pub const CRASH_EXIT_CODE: u32 = 0x00C0_FFEE;

/// Fixed so the driver knows which journal file to decode.
pub const SESSION_ID: &str = "crash-gate-session";
