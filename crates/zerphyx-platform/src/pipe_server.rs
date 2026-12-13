//! The service's end of the named pipe: the privilege boundary.
//!
//! This module moves bytes and knows who is on the other end; framing and
//! the message set live in `zerphyx-ipc`, and what a client may do is
//! decided by `zerphyxd`. What is enforced here, at the OS level:
//!
//! * **An explicit, protected DACL** ([`PipeSecurity::service`]), never the
//!   default and never a null DACL. Interactive users get exactly
//!   [`CLIENT_ACCESS`]: read, write data, write attributes -- and NOT
//!   `FILE_APPEND_DATA`, which on a pipe means `FILE_CREATE_PIPE_INSTANCE`.
//!   `GENERIC_WRITE` (as ARCHITECTURE.md first said) would include it and
//!   let any user add a server instance of its own beside the service's and
//!   answer clients in its place.
//! * **`FILE_FLAG_FIRST_PIPE_INSTANCE`** on the first instance: if anyone
//!   already holds the name, binding fails instead of becoming a second
//!   instance of someone else's pipe.
//! * **`PIPE_REJECT_REMOTE_CLIENTS`**: local callers only.
//! * **The client's process id** for every connection
//!   (`GetNamedPipeClientProcessId`), for identity checks above this layer.
//!
//! I/O is overlapped under a blocking API, so one thread can wait for the
//! next request while another writes an event on the same connection --
//! synchronous handles serialize the two, and a pending read would hold
//! every event back. Each call waits for its own completion, so no
//! `OVERLAPPED` outlives the stack frame that owns it.

use std::io;
use std::sync::Arc;

use windows::Win32::Foundation::{
    CloseHandle, ERROR_BROKEN_PIPE, ERROR_IO_PENDING, ERROR_PIPE_CONNECTED, ERROR_SUCCESS, HANDLE,
    HLOCAL, INVALID_HANDLE_VALUE, LocalFree, WAIT_OBJECT_0,
};
use windows::Win32::Security::Authorization::{
    ConvertSecurityDescriptorToStringSecurityDescriptorW, GetSecurityInfo, SDDL_REVISION_1,
    SE_KERNEL_OBJECT,
};
use windows::Win32::Security::{
    DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES,
};
use windows::Win32::Storage::FileSystem::{
    FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, PIPE_ACCESS_DUPLEX, ReadFile, WriteFile,
};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeClientProcessId, PIPE_READMODE_BYTE,
    PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects};
use windows::core::{HSTRING, PCWSTR, PWSTR};

use crate::data_directory::Descriptor;
use crate::win32_util::windows_error_text;

/// What an interactive user may do to the pipe: `FILE_GENERIC_READ`
/// (`0x120089`) | `FILE_WRITE_DATA` (`0x2`) | `FILE_WRITE_ATTRIBUTES`
/// (`0x100`). Clients must open the pipe asking for exactly this; asking
/// for `GENERIC_WRITE` is refused.
pub const CLIENT_ACCESS: u32 = 0x0012_018B;

/// `SYSTEM` and `Administrators` full control, interactive users
/// [`CLIENT_ACCESS`], nobody else. `P`: inherits nothing. `IU` rather than
/// the console user's own SID: the service would otherwise have to rebuild
/// the DACL on every logon and session switch, and mutating requests are
/// checked for an interactive session again above this layer.
pub const SERVICE_PIPE_SDDL: &str = "D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;0x12018b;;;IU)";

/// More instances than this many clients at once are refused, so a local
/// process cannot exhaust the service by opening connections.
const MAX_INSTANCES: u32 = 16;
const BUFFER_SIZE: u32 = 64 * 1024;

/// The security descriptor the pipe is created with.
#[derive(Debug, Clone)]
pub struct PipeSecurity {
    sddl: String,
}

impl PipeSecurity {
    /// What `zerphyxd` uses.
    #[must_use]
    pub fn service() -> Self {
        Self::from_sddl(SERVICE_PIPE_SDDL)
    }

    /// Any DACL. For tests: an unelevated test process is neither `SYSTEM`
    /// nor `Administrators`, so under the service DACL it could create the
    /// first instance but never a second one.
    #[must_use]
    pub fn from_sddl(sddl: &str) -> Self {
        Self {
            sddl: sddl.to_owned(),
        }
    }
}

/// A kernel handle, closed on drop.
#[derive(Debug)]
struct Owned(HANDLE);

// SAFETY: a pipe or event handle may be used from any thread; every
// operation on it is a kernel call that does its own synchronization.
unsafe impl Send for Owned {}
// SAFETY: as above -- `&Owned` only ever reaches thread-safe kernel calls.
unsafe impl Sync for Owned {}

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: a handle this value owns, closed exactly once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// A `windows` error as the `io::Error` std would have produced: the Win32
/// code, not the HRESULT wrapping it, so `raw_os_error` and `kind` work.
fn os_error(error: windows::core::Error) -> io::Error {
    let code = error.code().0.cast_unsigned();
    if code & 0xFFFF_0000 == 0x8007_0000 {
        io::Error::from_raw_os_error((code & 0xFFFF).cast_signed())
    } else {
        io::Error::other(windows_error_text(&error))
    }
}

fn event() -> io::Result<Owned> {
    // SAFETY: an unnamed, manual-reset, initially unsignalled event with
    // default security; the handle is owned by `Owned`.
    unsafe { CreateEventW(None, true, false, PCWSTR::null()) }
        .map(Owned)
        .map_err(os_error)
}

/// Runs one overlapped operation to completion on `handle`, waiting for it
/// on the calling thread. `start` issues the call with the `OVERLAPPED`.
fn overlapped(
    handle: HANDLE,
    start: impl FnOnce(*mut OVERLAPPED) -> windows::core::Result<()>,
) -> io::Result<u32> {
    let done = event()?;
    let mut operation = OVERLAPPED {
        hEvent: done.0,
        ..OVERLAPPED::default()
    };
    match start(&raw mut operation) {
        Ok(()) => {}
        Err(error) if error.code() == ERROR_IO_PENDING.to_hresult() => {}
        Err(error) => return Err(os_error(error)),
    }
    let mut transferred = 0_u32;
    // SAFETY: `operation` lives until this call returns, and with
    // bWait = TRUE it returns only once the operation has completed (or was
    // cancelled), so Windows never writes to it afterwards.
    unsafe { GetOverlappedResult(handle, &raw const operation, &raw mut transferred, true) }
        .map_err(os_error)?;
    Ok(transferred)
}

fn create_instance(name: &str, security: &PipeSecurity, first: bool) -> io::Result<Owned> {
    let descriptor = Descriptor::from_sddl(&security.sddl).map_err(io::Error::other)?;
    let attributes = SECURITY_ATTRIBUTES {
        nLength: u32::try_from(size_of::<SECURITY_ATTRIBUTES>()).unwrap_or(u32::MAX),
        lpSecurityDescriptor: descriptor.0.0,
        bInheritHandle: false.into(),
    };
    let mut open_mode = PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED;
    if first {
        open_mode |= FILE_FLAG_FIRST_PIPE_INSTANCE;
    }
    // SAFETY: `name` and `attributes` (and the descriptor it points into)
    // outlive the call; the returned handle is owned by `Owned`.
    let handle = unsafe {
        CreateNamedPipeW(
            &HSTRING::from(name),
            open_mode,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            MAX_INSTANCES,
            BUFFER_SIZE,
            BUFFER_SIZE,
            0,
            Some(&raw const attributes),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        let error = io::Error::last_os_error();
        // FIRST_PIPE_INSTANCE fails with access denied when the name exists.
        return Err(
            if first && error.kind() == io::ErrorKind::PermissionDenied {
                io::Error::new(
                    io::ErrorKind::AddrInUse,
                    format!("pipe {name} already exists: another process holds the name"),
                )
            } else {
                error
            },
        );
    }
    Ok(Owned(handle))
}

/// The pipe name, held by this process. Hands out one connection per
/// [`accept`](Self::accept).
#[derive(Debug)]
pub struct PipeListener {
    name: String,
    security: PipeSecurity,
    /// The instance waiting for the next client. There is always one, so the
    /// name never lapses while the listener lives.
    waiting: Owned,
    stop: Arc<Owned>,
}

/// Wakes a thread blocked in [`PipeListener::accept`], from any thread.
#[derive(Debug, Clone)]
pub struct ListenerStop(Arc<Owned>);

impl ListenerStop {
    pub fn stop(&self) {
        // SAFETY: a live event handle kept alive by the Arc.
        let _ = unsafe { SetEvent(self.0.0) };
    }
}

impl PipeListener {
    /// Creates the first instance of `name`. Fails if the name is taken --
    /// by an earlier copy of the service or by a squatter.
    pub fn bind(name: &str, security: PipeSecurity) -> io::Result<Self> {
        let waiting = create_instance(name, &security, true)?;
        Ok(Self {
            name: name.to_owned(),
            security,
            waiting,
            stop: Arc::new(event()?),
        })
    }

    #[must_use]
    pub fn stopper(&self) -> ListenerStop {
        ListenerStop(Arc::clone(&self.stop))
    }

    /// Waits for a client. Returns `ErrorKind::Interrupted` once
    /// [`ListenerStop::stop`] was called; every later call returns the same.
    pub fn accept(&mut self) -> io::Result<PipeConnection> {
        let instance = self.waiting.0;
        let connected = event()?;
        let mut operation = OVERLAPPED {
            hEvent: connected.0,
            ..OVERLAPPED::default()
        };
        // SAFETY: `operation` stays alive and in place until the operation
        // has completed or been cancelled and waited for, below.
        match unsafe { ConnectNamedPipe(instance, Some(&raw mut operation)) } {
            Ok(()) => {}
            Err(error) if error.code() == ERROR_PIPE_CONNECTED.to_hresult() => {}
            Err(error) if error.code() == ERROR_IO_PENDING.to_hresult() => {
                // SAFETY: two live event handles.
                let woke =
                    unsafe { WaitForMultipleObjects(&[connected.0, self.stop.0], false, INFINITE) };
                if woke != WAIT_OBJECT_0 {
                    // SAFETY: cancels only this operation, then waits for it
                    // so `operation` is no longer referenced by Windows.
                    unsafe {
                        let _ = CancelIoEx(instance, Some(&raw const operation));
                        let mut ignored = 0_u32;
                        let _ = GetOverlappedResult(
                            instance,
                            &raw const operation,
                            &raw mut ignored,
                            true,
                        );
                    }
                    return Err(io::Error::new(
                        io::ErrorKind::Interrupted,
                        "listener stopped",
                    ));
                }
                let mut ignored = 0_u32;
                // SAFETY: the operation has completed; this reads its status.
                unsafe {
                    GetOverlappedResult(instance, &raw const operation, &raw mut ignored, false)
                }
                .map_err(os_error)?;
            }
            Err(error) => return Err(os_error(error)),
        }

        let mut client_pid = 0_u32;
        // SAFETY: a connected instance and a valid out-pointer.
        unsafe { GetNamedPipeClientProcessId(instance, &raw mut client_pid) }.map_err(os_error)?;

        // Replace the instance before handing this one out, so the name is
        // always held by a waiting instance of ours.
        let next = create_instance(&self.name, &self.security, false)?;
        let handle = std::mem::replace(&mut self.waiting, next);
        Ok(PipeConnection {
            handle,
            client_pid,
            client_session: session_of(client_pid),
        })
    }

    /// The DACL actually on the pipe, as SDDL, read back from the kernel.
    pub fn dacl_sddl(&self) -> io::Result<String> {
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        // SAFETY: a live pipe handle; Windows allocates the descriptor,
        // freed below.
        let status = unsafe {
            GetSecurityInfo(
                self.waiting.0,
                SE_KERNEL_OBJECT,
                DACL_SECURITY_INFORMATION,
                None,
                None,
                None,
                None,
                Some(&raw mut descriptor),
            )
        };
        if status != ERROR_SUCCESS {
            return Err(io::Error::from_raw_os_error(status.0.cast_signed()));
        }
        let descriptor = Descriptor(descriptor);
        let mut text = PWSTR::null();
        // SAFETY: a valid descriptor; Windows allocates `text`, freed below.
        unsafe {
            ConvertSecurityDescriptorToStringSecurityDescriptorW(
                descriptor.0,
                SDDL_REVISION_1,
                DACL_SECURITY_INFORMATION,
                &raw mut text,
                None,
            )
        }
        .map_err(|error| io::Error::other(windows_error_text(&error)))?;
        // SAFETY: a NUL-terminated string Windows just wrote.
        let sddl = unsafe { text.to_string() }.map_err(io::Error::other);
        // SAFETY: LocalAlloc'd by the conversion, freed once.
        unsafe { LocalFree(Some(HLOCAL(text.0.cast()))) };
        sddl
    }
}

/// One client. `Read` and `Write` are implemented on `&PipeConnection`, so
/// one thread can read while another writes (share it in an `Arc`).
#[derive(Debug)]
pub struct PipeConnection {
    handle: Owned,
    client_pid: u32,
    client_session: Option<u32>,
}

/// The Terminal Services session `pid` runs in; `None` if it cannot be read
/// (the process may already be gone).
fn session_of(pid: u32) -> Option<u32> {
    let mut session = 0_u32;
    // SAFETY: plain value and a valid out-pointer.
    unsafe { ProcessIdToSessionId(pid, &raw mut session) }
        .ok()
        .map(|()| session)
}

impl PipeConnection {
    /// The process on the other end, as the kernel reports it.
    #[must_use]
    pub const fn client_pid(&self) -> u32 {
        self.client_pid
    }

    /// The client's session, read when it connected. Session 0 is where
    /// services run; an interactive user is never there.
    #[must_use]
    pub const fn client_session(&self) -> Option<u32> {
        self.client_session
    }

    /// Aborts any read or write in progress on this connection, from any
    /// thread; they return `ErrorKind::Interrupted`-like aborted errors.
    pub fn cancel(&self) {
        // SAFETY: a live handle; cancels every pending operation on it.
        let _ = unsafe { CancelIoEx(self.handle.0, None) };
    }
}

impl io::Read for &PipeConnection {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let handle = self.handle.0;
        let len = buf.len().min(u32::MAX as usize);
        let read = overlapped(handle, |operation| {
            // SAFETY: `buf` outlives the operation, which `overlapped` waits
            // for before returning.
            unsafe { ReadFile(handle, buf.get_mut(..len), None, Some(operation)) }
        });
        match read {
            Ok(count) => Ok(count as usize),
            // The client closed its end: end of stream, not an error.
            Err(error) if error.raw_os_error() == Some(ERROR_BROKEN_PIPE.0.cast_signed()) => Ok(0),
            Err(error) => Err(error),
        }
    }
}

impl io::Write for &PipeConnection {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let handle = self.handle.0;
        let len = buf.len().min(u32::MAX as usize);
        let written = overlapped(handle, |operation| {
            // SAFETY: as in `read`.
            unsafe { WriteFile(handle, buf.get(..len), None, Some(operation)) }
        })?;
        Ok(written as usize)
    }

    /// Writes complete once the data is in the pipe's buffer; there is
    /// nothing further to flush.
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
