//! The throwaway service the elevated gate stops, disables and restores.
//!
//! Its binary is the crash harness itself in `--mode service`: a real SCM
//! service that reports running, stops when told to, and does nothing else.
//! A placeholder such as `cmd.exe` cannot be used -- it never connects to the
//! SCM, so it can be created but never started, and a service that never
//! runs cannot prove that recovery restarts it.
//!
//! Like `scratch`, everything here is raw Win32, deliberately not the service
//! adapters under test. Installing, resetting and removing need an elevated
//! token; the gate only builds this under `--features platform-tests`.

use std::path::Path;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::ERROR_INSUFFICIENT_BUFFER;
use windows::Win32::System::Services::{
    ChangeServiceConfigW, CloseServiceHandle, ControlService, CreateServiceW, DeleteService,
    ENUM_SERVICE_TYPE, OpenSCManagerW, OpenServiceW, QUERY_SERVICE_CONFIGW, QueryServiceConfigW,
    QueryServiceStatus, SC_HANDLE, SC_MANAGER_ALL_ACCESS, SERVICE_ALL_ACCESS, SERVICE_CONTROL_STOP,
    SERVICE_DEMAND_START, SERVICE_ERROR, SERVICE_ERROR_NORMAL, SERVICE_NO_CHANGE, SERVICE_RUNNING,
    SERVICE_STATUS, SERVICE_STOPPED, SERVICE_WIN32_OWN_PROCESS, StartServiceW,
};
use windows::core::{HSTRING, PCWSTR, w};

/// The baseline start type: demand start, the start type of most services
/// the policy disables, and one the harness can be started from.
pub const BASELINE_START_TYPE: u32 = SERVICE_DEMAND_START.0;

/// Starting and stopping the harness takes well under a second; this only
/// bounds a wedged service.
const TIMEOUT: Duration = Duration::from_secs(30);

struct Handle(SC_HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: an SCM or service handle owned by this value, closed once.
        let _ = unsafe { CloseServiceHandle(self.0) };
    }
}

fn manager() -> Result<Handle, String> {
    // SAFETY: the local, active SCM database; the handle is owned by Handle.
    unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_ALL_ACCESS) }
        .map(Handle)
        .map_err(|error| format!("OpenSCManager failed: {error}"))
}

fn open(name: &str) -> Result<Handle, String> {
    let manager = manager()?;
    let wide = HSTRING::from(name);
    // SAFETY: live SCM handle; `wide` is NUL-terminated and outlives the call.
    unsafe { OpenServiceW(manager.0, &wide, SERVICE_ALL_ACCESS) }
        .map(Handle)
        .map_err(|error| format!("OpenService({name}) failed: {error}"))
}

fn state(service: &Handle) -> Result<u32, String> {
    let mut status = SERVICE_STATUS::default();
    // SAFETY: live handle with query access; `status` is writable.
    unsafe { QueryServiceStatus(service.0, &raw mut status) }
        .map_err(|error| format!("QueryServiceStatus failed: {error}"))?;
    Ok(status.dwCurrentState.0)
}

fn start_type(service: &Handle) -> Result<u32, String> {
    let mut needed = 0_u32;
    // SAFETY: a null buffer of size 0 only asks for the size, into `needed`.
    match unsafe { QueryServiceConfigW(service.0, None, 0, &raw mut needed) } {
        Err(error) if error.code() == ERROR_INSUFFICIENT_BUFFER.to_hresult() => {}
        other => return Err(format!("QueryServiceConfig size probe: {other:?}")),
    }
    // u64 storage keeps the buffer aligned for the pointers in the struct.
    let mut buffer = vec![0_u64; (needed as usize).div_ceil(8).max(1)];
    let config = buffer.as_mut_ptr().cast::<QUERY_SERVICE_CONFIGW>();
    let size = u32::try_from(buffer.len() * 8).unwrap_or(u32::MAX);
    // SAFETY: `config` points at `size` writable, aligned bytes, at least
    // the `needed` the probe asked for.
    unsafe { QueryServiceConfigW(service.0, Some(config), size, &raw mut needed) }
        .map_err(|error| format!("QueryServiceConfig failed: {error}"))?;
    // SAFETY: the call succeeded, so the struct is initialized; only a plain
    // integer field is read.
    Ok(unsafe { (*config).dwStartType.0 })
}

fn set_start_type(service: &Handle, start_type: u32) -> Result<(), String> {
    // SAFETY: live handle with SERVICE_CHANGE_CONFIG; SERVICE_NO_CHANGE and
    // null pointers leave every other field as it is.
    unsafe {
        ChangeServiceConfigW(
            service.0,
            ENUM_SERVICE_TYPE(SERVICE_NO_CHANGE),
            windows::Win32::System::Services::SERVICE_START_TYPE(start_type),
            SERVICE_ERROR(SERVICE_NO_CHANGE),
            PCWSTR::null(),
            PCWSTR::null(),
            None,
            PCWSTR::null(),
            PCWSTR::null(),
            PCWSTR::null(),
            PCWSTR::null(),
        )
    }
    .map_err(|error| format!("ChangeServiceConfig failed: {error}"))
}

fn wait_for(service: &Handle, wanted: u32) -> Result<(), String> {
    let deadline = Instant::now() + TIMEOUT;
    loop {
        let now = state(service)?;
        if now == wanted {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(format!("service state {now}, waited for {wanted}"));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn stop(service: &Handle) {
    let mut status = SERVICE_STATUS::default();
    // SAFETY: live handle with SERVICE_STOP; `status` is writable. Failure
    // means it was not running.
    if unsafe { ControlService(service.0, SERVICE_CONTROL_STOP, &raw mut status) }.is_ok() {
        let _ = wait_for(service, SERVICE_STOPPED.0);
    }
}

/// `state=<n> start=<n>`, or why it could not be read. Compared verbatim by
/// the gate, like the rest of the probe.
#[must_use]
pub fn probe(name: &str) -> String {
    let read = open(name).and_then(|service| Ok((state(&service)?, start_type(&service)?)));
    match read {
        Ok((state, start)) => format!("Service.state={state}\nService.start={start}\n"),
        Err(reason) => format!("Service=unreadable({reason})\n"),
    }
}

/// Demand start, running: the world every iteration starts from.
pub fn reset_baseline(name: &str) -> Result<(), String> {
    let service = open(name)?;
    set_start_type(&service, BASELINE_START_TYPE)?;
    let now = state(&service)?;
    if now == SERVICE_RUNNING.0 {
        return Ok(());
    }
    if now != SERVICE_STOPPED.0 {
        wait_for(&service, SERVICE_STOPPED.0)?;
    }
    // SAFETY: live handle with SERVICE_START; no arguments.
    unsafe { StartServiceW(service.0, None) }
        .map_err(|error| format!("StartService({name}) failed: {error}"))?;
    wait_for(&service, SERVICE_RUNNING.0)
}

/// A registered service, stopped and deleted on drop.
#[derive(Debug)]
pub struct GateService {
    pub name: String,
}

impl GateService {
    /// Registers `harness --mode service` as a demand-start service under a
    /// name unique to this process. It runs as `LocalService`, not
    /// `LocalSystem`: the binary sits in a user-writable `target` directory,
    /// and the gate has no reason to run it with more than the least.
    pub fn install(harness: &Path) -> Result<Self, String> {
        let name = format!("ZerphyxCrashGateSvc-{}", std::process::id());
        remove(&name);

        let manager = manager()?;
        let wide = HSTRING::from(name.as_str());
        let command = HSTRING::from(format!("\"{}\" --mode service", harness.display()));
        // SAFETY: live SCM handle; every string is NUL-terminated and
        // outlives the call. The returned handle is closed at once.
        let service = unsafe {
            CreateServiceW(
                manager.0,
                &wide,
                &wide,
                SERVICE_ALL_ACCESS,
                SERVICE_WIN32_OWN_PROCESS,
                SERVICE_DEMAND_START,
                SERVICE_ERROR_NORMAL,
                &command,
                PCWSTR::null(),
                None,
                PCWSTR::null(),
                w!(r"NT AUTHORITY\LocalService"),
                PCWSTR::null(),
            )
        }
        .map(Handle)
        .map_err(|error| format!("CreateService({name}) failed: {error}"))?;
        drop(service);
        Ok(Self { name })
    }
}

impl Drop for GateService {
    fn drop(&mut self) {
        remove(&self.name);
    }
}

/// Stops and deletes `name`. Failure means there was nothing to remove.
fn remove(name: &str) {
    if let Ok(service) = open(name) {
        stop(&service);
        // SAFETY: opened with SERVICE_ALL_ACCESS, which includes DELETE.
        let _ = unsafe { DeleteService(service.0) };
    }
}
