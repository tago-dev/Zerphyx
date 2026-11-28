//! Zerphyx platform layer: Win32 implementations of the `zerphyx-core` ports.
//!
//! This is the only crate in the workspace allowed to contain `unsafe`. Every
//! `unsafe` block carries a `// SAFETY:` comment (enforced by clippy), and no
//! raw `HANDLE`, `HKEY` or wide string crosses the public API: values arrive
//! and leave as [`zerphyx_core::MutationValue`] and UTF-8 `String`s.
//!
//! Everything that touches Win32 is compiled on Windows only. The policy
//! loader needs no Win32, so it builds everywhere: the Linux portability job
//! checks the real `policy.toml` through it.
//!
//! Port status (MIGRATION.md, phase R2): the file journal, every adapter
//! (power, timer, process, service, privilege, registry) and the policy
//! loader. The crash harness, the ETW watcher and the `%ProgramData%` ACL
//! follow.

pub mod policy_loader;

pub use policy_loader::{PolicyError, load_policy, parse_policy};

#[cfg(windows)]
pub mod data_directory;
#[cfg(windows)]
pub mod file_journal;
#[cfg(windows)]
pub mod pipe_server;
#[cfg(windows)]
pub mod power_adapter;
#[cfg(windows)]
pub mod privilege_adapter;
#[cfg(windows)]
pub mod process_adapter;
#[cfg(windows)]
pub mod process_watcher;
#[cfg(windows)]
pub mod registry_adapter;
#[cfg(windows)]
pub mod service_adapter;
#[cfg(windows)]
pub mod timer_adapter;
#[cfg(windows)]
pub mod win32_util;

#[cfg(windows)]
pub use data_directory::{Owner, prepare_data_directory, secure_directory};
#[cfg(windows)]
pub use file_journal::{FileJournal, default_journal_directory};
#[cfg(windows)]
pub use pipe_server::{CLIENT_ACCESS, ListenerStop, PipeConnection, PipeListener, PipeSecurity};
#[cfg(windows)]
pub use power_adapter::PowerAdapter;
#[cfg(windows)]
pub use privilege_adapter::PrivilegeAdapter;
#[cfg(windows)]
pub use process_adapter::{ProcessAdapter, ProcessIdentity, ProcessQuery};
#[cfg(windows)]
pub use process_watcher::{AutoWatcher, EtwWatcher, PollingWatcher};
#[cfg(windows)]
pub use registry_adapter::{Hive, RegistryAdapter, RegistryTarget};
#[cfg(windows)]
pub use service_adapter::{ServiceRunStateAdapter, ServiceStartTypeAdapter};
#[cfg(windows)]
pub use timer_adapter::TimerAdapter;
