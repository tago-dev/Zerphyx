//! Contracts the domain depends on. Implemented by `zerphyx-platform`.
//!
//! No Win32 type appears in any signature: values cross the boundary as
//! [`MutationValue`](crate::MutationValue), never as `HKEY` or `DWORD`.

pub mod journal;
pub mod log_sink;
pub mod mutation_adapter;
pub mod process_watcher;
pub mod system_query;
