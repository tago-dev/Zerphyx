//! Zerphyx platform layer: Win32 implementations of the `zerphyx-core` ports.
//!
//! This is the only crate in the workspace allowed to contain `unsafe`. Every
//! `unsafe` block carries a `// SAFETY:` comment (enforced by clippy), and no
//! raw `HANDLE`, `HKEY` or wide string crosses the public API: values arrive
//! and leave as [`zerphyx_core::MutationValue`] and UTF-8 `String`s.
//!
//! On any OS other than Windows the crate is empty, so the workspace still
//! builds and tests on the Linux portability job.
//!
//! Port status (MIGRATION.md, phase R2): the file journal and the power,
//! timer, process, service, privilege and registry adapters. The policy
//! loader, the crash harness, the ETW watcher and the `%ProgramData%` ACL
//! follow.

#![cfg(windows)]

pub mod file_journal;
pub mod power_adapter;
pub mod privilege_adapter;
pub mod process_adapter;
pub mod registry_adapter;
pub mod service_adapter;
pub mod timer_adapter;
pub mod win32_util;

pub use file_journal::{FileJournal, default_journal_directory};
pub use power_adapter::PowerAdapter;
pub use privilege_adapter::PrivilegeAdapter;
pub use process_adapter::{ProcessAdapter, ProcessIdentity, ProcessQuery};
pub use registry_adapter::{Hive, RegistryAdapter, RegistryTarget};
pub use service_adapter::{ServiceRunStateAdapter, ServiceStartTypeAdapter};
pub use timer_adapter::TimerAdapter;
