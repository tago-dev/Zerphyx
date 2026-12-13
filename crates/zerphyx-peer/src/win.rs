//! The Win32 reads behind [`verify_server`]. Read-only: every handle is
//! opened for query access and closed on return.

use std::os::windows::io::AsRawHandle;

use windows::Win32::Foundation::{
    CloseHandle, ERROR_INSUFFICIENT_BUFFER, ERROR_SERVICE_DOES_NOT_EXIST, HANDLE,
};
use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
use windows::Win32::System::Pipes::GetNamedPipeServerProcessId;
use windows::Win32::System::Services::{
    CloseServiceHandle, OpenSCManagerW, OpenServiceW, QUERY_SERVICE_CONFIGW, QueryServiceConfigW,
    QueryServiceStatusEx, SC_HANDLE, SC_MANAGER_CONNECT, SC_STATUS_PROCESS_INFO,
    SERVICE_QUERY_CONFIG, SERVICE_QUERY_STATUS, SERVICE_STATUS_PROCESS, SERVICE_STOPPED,
};
use windows::Win32::System::Threading::{
    OpenProcess, OpenProcessToken, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};
use windows::core::{HSTRING, PCWSTR, PWSTR};

use crate::{Expected, ProcessRecord, Refusal, ServiceRecord, judge_console, judge_service};

fn text(error: &windows::core::Error) -> String {
    let message = error.message();
    let message = message.trim_end_matches(['\r', '\n', ' ']);
    format!("{message} (0x{:08X})", error.code().0.cast_unsigned())
}

/// Checks that the server end of `pipe`, a client handle from
/// `zerphyx_ipc::client::open`, is what `expected` says. Call it before
/// sending anything. Returns the server's PID.
pub fn verify_server(pipe: &std::fs::File, expected: &Expected) -> Result<u32, Refusal> {
    let pid = server_pid(pipe)?;
    match expected {
        Expected::Service { name } => judge_service(pid, name, service_record(name)?.as_ref())?,
        Expected::Console => judge_console(pid, &process_record(pid)?)?,
    }
    Ok(pid)
}

/// The process serving `pipe`'s instance, as the kernel reports it.
pub fn server_pid(pipe: &std::fs::File) -> Result<u32, Refusal> {
    let mut pid = 0_u32;
    // SAFETY: `pipe` owns a live pipe handle for the duration of the call,
    // and `pid` is a valid out-pointer.
    unsafe { GetNamedPipeServerProcessId(HANDLE(pipe.as_raw_handle()), &raw mut pid) }.map_err(
        |error| Refusal::Query(format!("GetNamedPipeServerProcessId: {}", text(&error))),
    )?;
    Ok(pid)
}

struct ScHandle(SC_HANDLE);

impl Drop for ScHandle {
    fn drop(&mut self) {
        // SAFETY: the handle came from OpenSCManagerW / OpenServiceW, is
        // owned by this value and is closed exactly once.
        let _ = unsafe { CloseServiceHandle(self.0) };
    }
}

struct Owned(HANDLE);

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: the handle came from OpenProcess / OpenProcessToken, is
        // owned by this value and is closed exactly once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// The SCM's record of `name`; `None` if no such service is installed.
/// `SERVICE_QUERY_STATUS | SERVICE_QUERY_CONFIG` is granted to every
/// authenticated user by the default service DACL, so this works
/// unelevated.
fn service_record(name: &str) -> Result<Option<ServiceRecord>, Refusal> {
    if name.is_empty() || name.contains('\0') {
        return Err(Refusal::Query(format!("{name:?} is not a service name")));
    }
    // SAFETY: null machine and database names select the local active SCM
    // database. The returned handle is owned by `ScHandle`.
    let manager = ScHandle(
        unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_CONNECT) }
            .map_err(|error| Refusal::Query(format!("OpenSCManager: {}", text(&error))))?,
    );
    let wide = HSTRING::from(name);
    // SAFETY: `manager.0` is a live SCM handle and `wide` is a
    // NUL-terminated UTF-16 string that outlives the call.
    let opened = unsafe {
        OpenServiceW(
            manager.0,
            &wide,
            SERVICE_QUERY_STATUS | SERVICE_QUERY_CONFIG,
        )
    };
    let service = match opened {
        Ok(handle) => ScHandle(handle),
        Err(error) if error.code() == ERROR_SERVICE_DOES_NOT_EXIST.to_hresult() => {
            return Ok(None);
        }
        Err(error) => {
            return Err(Refusal::Query(format!(
                "OpenService({name}): {}",
                text(&error)
            )));
        }
    };

    let pid = service_pid(&service)?;
    let (account, binary_path) = service_config(&service)?;
    Ok(Some(ServiceRecord {
        pid,
        account,
        binary_path,
    }))
}

fn service_pid(service: &ScHandle) -> Result<u32, Refusal> {
    let mut status = SERVICE_STATUS_PROCESS::default();
    let mut needed = 0_u32;
    // SAFETY: the slice covers exactly `status`, one SERVICE_STATUS_PROCESS,
    // which is what SC_STATUS_PROCESS_INFO writes; it lives past the call.
    let buffer = unsafe {
        std::slice::from_raw_parts_mut(
            (&raw mut status).cast::<u8>(),
            size_of::<SERVICE_STATUS_PROCESS>(),
        )
    };
    // SAFETY: `service.0` is live and opened with SERVICE_QUERY_STATUS;
    // `buffer` is writable for its whole length.
    unsafe {
        QueryServiceStatusEx(
            service.0,
            SC_STATUS_PROCESS_INFO,
            Some(buffer),
            &raw mut needed,
        )
    }
    .map_err(|error| Refusal::Query(format!("QueryServiceStatusEx: {}", text(&error))))?;
    if status.dwCurrentState == SERVICE_STOPPED {
        return Ok(0);
    }
    Ok(status.dwProcessId)
}

/// Reads a string field of a `QUERY_SERVICE_CONFIGW`.
///
/// # Safety
///
/// `field` is null or points at a NUL-terminated UTF-16 string that stays
/// valid for the call.
unsafe fn wide_field(field: PWSTR) -> Result<String, Refusal> {
    if field.is_null() {
        return Ok(String::new());
    }
    // SAFETY: per this function's contract.
    unsafe { field.to_string() }
        .map_err(|_| Refusal::Query("the service configuration is not valid UTF-16".to_owned()))
}

/// The service's account and command line.
fn service_config(service: &ScHandle) -> Result<(String, String), Refusal> {
    let mut needed = 0_u32;
    // SAFETY: a null buffer with size 0 asks only for the required size,
    // written to `needed`.
    let probe = unsafe { QueryServiceConfigW(service.0, None, 0, &raw mut needed) };
    match probe {
        Err(error) if error.code() == ERROR_INSUFFICIENT_BUFFER.to_hresult() => {}
        Err(error) => {
            return Err(Refusal::Query(format!(
                "QueryServiceConfig: {}",
                text(&error)
            )));
        }
        Ok(()) => {
            return Err(Refusal::Query(
                "QueryServiceConfig reported an empty configuration".to_owned(),
            ));
        }
    }
    // u64 storage keeps the buffer aligned for QUERY_SERVICE_CONFIGW, whose
    // fields include pointers.
    let words = (needed as usize).div_ceil(size_of::<u64>()).max(1);
    let mut buffer = vec![0_u64; words];
    let config = buffer.as_mut_ptr().cast::<QUERY_SERVICE_CONFIGW>();
    let size = u32::try_from(words * size_of::<u64>()).unwrap_or(u32::MAX);
    // SAFETY: `config` points at `size` writable, 8-byte-aligned bytes, at
    // least the `needed` the probe asked for.
    unsafe { QueryServiceConfigW(service.0, Some(config), size, &raw mut needed) }
        .map_err(|error| Refusal::Query(format!("QueryServiceConfig: {}", text(&error))))?;
    // SAFETY: the call succeeded, so `config` is an initialized
    // QUERY_SERVICE_CONFIGW whose string pointers are null or point into
    // `buffer`, which is alive until the end of this function.
    let (account, binary) = unsafe {
        (
            wide_field((*config).lpServiceStartName)?,
            wide_field((*config).lpBinaryPathName)?,
        )
    };
    Ok((account, binary))
}

/// A console-mode server's image and elevation. Opening another user's
/// process, or an elevated one from an unelevated client, may be refused:
/// that is reported, not guessed around.
fn process_record(pid: u32) -> Result<ProcessRecord, Refusal> {
    // SAFETY: plain values; the returned handle is owned by `Owned`.
    let process = Owned(
        unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.map_err(|error| {
            Refusal::Query(format!(
                "cannot open server process {pid}: {}",
                text(&error)
            ))
        })?,
    );

    let image = process_image(pid).map_err(Refusal::Query)?;

    let mut token = HANDLE::default();
    // SAFETY: `process.0` is live and `token` is a valid out-pointer; the
    // returned handle is owned by `Owned`.
    unsafe { OpenProcessToken(process.0, TOKEN_QUERY, &raw mut token) }.map_err(|error| {
        Refusal::Query(format!(
            "cannot read the server's token (process {pid}): {}",
            text(&error)
        ))
    })?;
    let token = Owned(token);

    let mut elevation = TOKEN_ELEVATION::default();
    let mut written = 0_u32;
    let size = u32::try_from(size_of::<TOKEN_ELEVATION>()).unwrap_or(u32::MAX);
    // SAFETY: `elevation` is exactly the TOKEN_ELEVATION that TokenElevation
    // writes, `size` is its size, and `written` is a valid out-pointer.
    unsafe {
        GetTokenInformation(
            token.0,
            TokenElevation,
            Some((&raw mut elevation).cast()),
            size,
            &raw mut written,
        )
    }
    .map_err(|error| Refusal::Query(format!("GetTokenInformation: {}", text(&error))))?;

    Ok(ProcessRecord {
        image,
        elevated: elevation.TokenIsElevated != 0,
    })
}

/// The full Win32 path of the image process `pid` was started from.
/// `PROCESS_QUERY_LIMITED_INFORMATION` is enough, so this works on another
/// user's process too when run as LocalSystem.
pub(crate) fn process_image(pid: u32) -> Result<String, String> {
    // SAFETY: plain values; the returned handle is owned by `Owned`.
    let process = Owned(
        unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }
            .map_err(|error| format!("cannot open process {pid}: {}", text(&error)))?,
    );
    let mut image = vec![0_u16; 32 * 1024];
    let mut length = u32::try_from(image.len()).unwrap_or(u32::MAX);
    // SAFETY: `image` is writable for `length` UTF-16 units and outlives
    // the call; `length` is a valid in/out pointer.
    unsafe {
        QueryFullProcessImageNameW(
            process.0,
            PROCESS_NAME_WIN32,
            PWSTR(image.as_mut_ptr()),
            &raw mut length,
        )
    }
    .map_err(|error| format!("QueryFullProcessImageName: {}", text(&error)))?;
    Ok(String::from_utf16_lossy(
        image.get(..length as usize).unwrap_or_default(),
    ))
}
