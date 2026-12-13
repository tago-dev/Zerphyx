//! The client's check that the server end of the pipe is `zerphyxd`
//! (ARCHITECTURE.md, "Security").
//!
//! The pipe's DACL and `FILE_FLAG_FIRST_PIPE_INSTANCE` stop a user from
//! joining the service's pipe, but not from creating `\\.\pipe\zerphyx`
//! while the service is stopped. A client that talks to such a squatter
//! would show the user whatever it answers. So before sending anything a
//! client asks the kernel which process serves its handle
//! (`GetNamedPipeServerProcessId`) and checks it is the service:
//!
//! * [`Expected::Service`] -- the normal case. The server PID must be the
//!   PID the Service Control Manager holds for the installed service, and
//!   the SCM must record that service as running `zerphyxd.exe` as
//!   `LocalSystem`. Only an administrator can install or reconfigure a
//!   service, so a standard user cannot pass this. It also needs no access
//!   to the service process itself, which a standard user does not have.
//! * [`Expected::Console`] -- `zerphyxd --console`, for development and
//!   tests: the server image must be `zerphyxd.exe` and its token elevated.
//!   A standard user cannot produce an elevated process either.
//!
//! [`signature`] is the other direction: the service's check that a client
//! is signed by a key it trusts (level 2 of ARCHITECTURE.md, "Security").
//!
//! Everything here reads; nothing changes the machine. The judgement is
//! portable and tested on every OS; only [`verify_server`] needs Windows.

#![cfg_attr(not(windows), forbid(unsafe_code))]

use std::fmt;

pub mod signature;
#[cfg(windows)]
mod win;
#[cfg(windows)]
mod win_signature;
#[cfg(windows)]
pub use win::{server_pid, verify_server};
#[cfg(windows)]
pub use win_signature::{signature_of_file, verify_client, verify_file};

/// The service's name in the SCM, as the installer registers it.
pub const SERVICE_NAME: &str = "Zerphyx";

/// The service executable's file name.
pub const SERVICE_EXECUTABLE: &str = "zerphyxd.exe";

/// What the pipe's server is expected to be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Expected {
    /// The installed service, by its SCM name ([`SERVICE_NAME`] unless a
    /// test installs its own).
    Service { name: String },
    /// `zerphyxd --console`: an elevated `zerphyxd.exe`.
    Console,
}

impl Expected {
    /// The installed service under its real name.
    #[must_use]
    pub fn service() -> Self {
        Self::Service {
            name: SERVICE_NAME.to_owned(),
        }
    }
}

/// What the SCM holds for the service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceRecord {
    /// The service's process; 0 when it is not running.
    pub pid: u32,
    /// `lpServiceStartName`: the account it runs as.
    pub account: String,
    /// `lpBinaryPathName`: the command line the SCM starts.
    pub binary_path: String,
}

/// What a console-mode server's process looks like.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessRecord {
    /// Full Win32 path of the image.
    pub image: String,
    pub elevated: bool,
}

/// Why the server end of the pipe is not trusted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The kernel did not report a server process.
    NoServerPid,
    /// No service of that name is installed.
    NotInstalled { service: String },
    /// The service is installed but not running, so whoever holds the
    /// pipe is something else.
    NotRunning { service: String },
    /// The pipe is served by a process other than the service's.
    OtherProcess { server_pid: u32, service_pid: u32 },
    /// The service is configured to run as another account.
    WrongAccount { account: String },
    /// The service, or the console server, is not `zerphyxd.exe`.
    WrongExecutable { image: String },
    /// A console server that is not elevated.
    NotElevated { pid: u32 },
    /// Windows could not answer a query, so nothing could be checked.
    Query(String),
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoServerPid => f.write_str("Windows did not report the pipe's server process"),
            Self::NotInstalled { service } => {
                write!(f, "the {service} service is not installed")
            }
            Self::NotRunning { service } => write!(f, "the {service} service is not running"),
            Self::OtherProcess {
                server_pid,
                service_pid,
            } => write!(
                f,
                "the pipe is served by process {server_pid}, not by the service (process {service_pid})"
            ),
            Self::WrongAccount { account } => {
                write!(f, "the service runs as {account:?}, not as LocalSystem")
            }
            Self::WrongExecutable { image } => {
                write!(f, "the server is {image:?}, not {SERVICE_EXECUTABLE}")
            }
            Self::NotElevated { pid } => write!(f, "the server (process {pid}) is not elevated"),
            Self::Query(what) => f.write_str(what),
        }
    }
}

impl std::error::Error for Refusal {}

/// Whether `account`, as the SCM reports `lpServiceStartName`, is
/// LocalSystem. The SCM stores what the installer passed, and both
/// spellings are accepted by `CreateService`.
#[must_use]
pub fn is_local_system(account: &str) -> bool {
    account.eq_ignore_ascii_case("LocalSystem")
        || account.eq_ignore_ascii_case(r".\LocalSystem")
        || account.eq_ignore_ascii_case(r"NT AUTHORITY\SYSTEM")
}

/// The executable's file name in a service command line, as the SCM
/// resolves it: a quoted path up to its closing quote; otherwise up to the
/// first `.exe`, so an unquoted path with spaces still resolves; otherwise
/// up to the first space. `None` if there is no name to read.
#[must_use]
pub fn executable_name(command_line: &str) -> Option<&str> {
    let line = command_line.trim_start();
    let path = if let Some(rest) = line.strip_prefix('"') {
        &rest[..rest.find('"')?]
    } else if let Some(end) = unquoted_exe_end(line) {
        &line[..end]
    } else {
        line.split_whitespace().next()?
    };
    let name = path.rsplit(['\\', '/']).next()?;
    (!name.is_empty()).then_some(name)
}

/// The end of the first `.exe` that ends a word, so `a.exe.b.exe` is read
/// whole and `C:\Program Files\x.exe --flag` stops before the flag.
fn unquoted_exe_end(line: &str) -> Option<usize> {
    // `to_ascii_lowercase` keeps byte offsets, so they index `line`.
    let lower = line.to_ascii_lowercase();
    lower
        .match_indices(".exe")
        .map(|(at, _)| at + 4)
        .find(|&end| lower[end..].chars().next().is_none_or(char::is_whitespace))
}

fn is_service_executable(image: &str) -> bool {
    executable_name(image).is_some_and(|name| name.eq_ignore_ascii_case(SERVICE_EXECUTABLE))
}

/// The service check: `server_pid` must be the running service's process,
/// and the service must be `zerphyxd.exe` running as LocalSystem.
/// `record` is `None` when no such service is installed.
pub fn judge_service(
    server_pid: u32,
    service: &str,
    record: Option<&ServiceRecord>,
) -> Result<(), Refusal> {
    if server_pid == 0 {
        return Err(Refusal::NoServerPid);
    }
    let Some(record) = record else {
        return Err(Refusal::NotInstalled {
            service: service.to_owned(),
        });
    };
    if record.pid == 0 {
        return Err(Refusal::NotRunning {
            service: service.to_owned(),
        });
    }
    if record.pid != server_pid {
        return Err(Refusal::OtherProcess {
            server_pid,
            service_pid: record.pid,
        });
    }
    if !is_local_system(&record.account) {
        return Err(Refusal::WrongAccount {
            account: record.account.clone(),
        });
    }
    if !is_service_executable(&record.binary_path) {
        return Err(Refusal::WrongExecutable {
            image: record.binary_path.clone(),
        });
    }
    Ok(())
}

/// The console check: an elevated `zerphyxd.exe`.
pub fn judge_console(server_pid: u32, process: &ProcessRecord) -> Result<(), Refusal> {
    if server_pid == 0 {
        return Err(Refusal::NoServerPid);
    }
    // The image path is a path, not a command line: quote it so a path
    // with spaces and no `.exe` is still read whole.
    if !is_service_executable(&format!("\"{}\"", process.image)) {
        return Err(Refusal::WrongExecutable {
            image: process.image.clone(),
        });
    }
    if !process.elevated {
        return Err(Refusal::NotElevated { pid: server_pid });
    }
    Ok(())
}
