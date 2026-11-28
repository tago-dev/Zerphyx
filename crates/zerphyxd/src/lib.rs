//! `zerphyxd`: the LocalSystem service at the centre of Zerphyx.
//!
//! * [`host`] -- requests onto use cases, start-up recovery.
//! * [`connection`] -- the per-connection gate in front of the host.
//! * [`wire`] -- domain values onto protocol types.
//! * `server` (Windows) -- the pipe loop: one host thread, a reader and a
//!   writer thread per client.

#![forbid(unsafe_code)]

pub mod connection;
pub mod host;
#[cfg(windows)]
pub mod server;
pub mod wire;
