//! Real-time ETW session on `Microsoft-Windows-Kernel-Process`.
//!
//! Replaces v1's WMI query, which had up to a second of latency and the WMI
//! provider's CPU cost. This is a passive, documented telemetry consumer
//! (SECURITY.md): it learns that a process started or stopped and never
//! opens, reads or attaches to anything because of it -- beyond reading the
//! image name of a process that just started, with the same query-limited
//! access the priority adapter already uses.
//!
//! From each event only `ProcessID` is read, through TDH by property name,
//! so nothing here depends on the event's field layout or version. The name
//! comes from the process itself at start (falling back to the event's
//! `ImageName`), and from this watcher's own record at stop.
//!
//! Lifecycle, and why each step matters:
//!
//! 1. `StartTraceW` creates the session. A real-time session outlives a
//!    crashed process, so one left behind under the same name is stopped and
//!    recreated -- otherwise every restart after a crash would fail.
//! 2. `EnableTraceEx2` subscribes to the process keyword only.
//! 3. The running games are snapshotted, so their exits are reported.
//! 4. `OpenTraceW` + `ProcessTrace` deliver events on a dedicated thread.
//!    `ProcessTrace` returns only when the session stops; if that happens
//!    without [`stop`](zerphyx_core::ProcessWatcher::stop) being called,
//!    someone else stopped the session and `Lost` is reported.

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::thread::JoinHandle;

use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, ERROR_SUCCESS, WIN32_ERROR};
use windows::Win32::System::Diagnostics::Etw::{
    CONTROLTRACE_HANDLE, CloseTrace, ControlTraceW, EVENT_CONTROL_CODE_ENABLE_PROVIDER,
    EVENT_RECORD, EVENT_TRACE_CONTROL_STOP, EVENT_TRACE_LOGFILEW, EVENT_TRACE_PROPERTIES,
    EVENT_TRACE_REAL_TIME_MODE, EnableTraceEx2, OpenTraceW, PROCESS_TRACE_MODE_EVENT_RECORD,
    PROCESS_TRACE_MODE_REAL_TIME, PROCESSTRACE_HANDLE, PROPERTY_DATA_DESCRIPTOR, ProcessTrace,
    StartTraceW, TdhGetProperty, TdhGetPropertySize, WNODE_FLAG_TRACED_GUID,
};
use windows::core::{GUID, HSTRING, PWSTR};
use zerphyx_core::{ActionResult, DetectedProcess, ProcessEvent, ProcessWatcher};

use super::running_games;
use crate::process_adapter::{executable_of, is_known};
use crate::win32_util::win32_error_text;

const BACKEND: &str = "etw";

/// The session name the service uses. Fixed, so a session left behind by a
/// crashed service is found and replaced on the next start.
pub const DEFAULT_SESSION_NAME: &str = "Zerphyx-ProcessWatcher";

/// `Microsoft-Windows-Kernel-Process`.
const KERNEL_PROCESS: GUID = GUID::from_u128(0x22fb2cd6_0e7b_422b_a0c7_2fad1fd0e716);
/// `WINEVENT_KEYWORD_PROCESS`: process start and stop, nothing else.
const KEYWORD_PROCESS: u64 = 0x10;
const TRACE_LEVEL_INFORMATION: u8 = 4;
const EVENT_PROCESS_START: u16 = 1;
const EVENT_PROCESS_STOP: u16 = 2;
/// `INVALID_PROCESSTRACE_HANDLE`.
const INVALID_PROCESSTRACE: u64 = u64::MAX;

/// An `EVENT_TRACE_PROPERTIES` followed by room for the session name, as
/// `StartTraceW` and `ControlTraceW` require. `u64` storage keeps it aligned.
struct Properties(Vec<u64>);

impl Properties {
    fn new(session_name: &str) -> Self {
        let header = size_of::<EVENT_TRACE_PROPERTIES>();
        // UTF-16 name plus terminator; Windows writes the name here.
        let name_bytes = (session_name.encode_utf16().count() + 1) * 2;
        let total = header + name_bytes;
        let mut storage = vec![0_u64; total.div_ceil(8)];
        let properties = storage.as_mut_ptr().cast::<EVENT_TRACE_PROPERTIES>();
        // SAFETY: `storage` is zeroed, 8-byte aligned and at least
        // `size_of::<EVENT_TRACE_PROPERTIES>()` bytes long.
        unsafe {
            (*properties).Wnode.BufferSize = u32::try_from(storage.len() * 8).unwrap_or(u32::MAX);
            (*properties).Wnode.Flags = WNODE_FLAG_TRACED_GUID;
            (*properties).Wnode.ClientContext = 1; // QueryPerformanceCounter timestamps
            (*properties).LogFileMode = EVENT_TRACE_REAL_TIME_MODE;
            (*properties).LoggerNameOffset = u32::try_from(header).unwrap_or(u32::MAX);
        }
        Self(storage)
    }

    fn as_mut_ptr(&mut self) -> *mut EVENT_TRACE_PROPERTIES {
        self.0.as_mut_ptr().cast()
    }
}

/// Stops the ETW session called `session_name`, if it exists.
///
/// Used to clear a session left behind by a crashed process; also how the
/// tests simulate another consumer stopping the session.
pub fn stop_etw_session(session_name: &str) -> Result<(), String> {
    let name = HSTRING::from(session_name);
    let mut properties = Properties::new(session_name);
    // SAFETY: a null handle selects the session by name; `properties` is a
    // correctly sized, writable EVENT_TRACE_PROPERTIES buffer.
    let status = unsafe {
        ControlTraceW(
            CONTROLTRACE_HANDLE::default(),
            &name,
            properties.as_mut_ptr(),
            EVENT_TRACE_CONTROL_STOP,
        )
    };
    match status {
        ERROR_SUCCESS => Ok(()),
        other => Err(format!(
            "stopping ETW session {session_name}: {}",
            win32_error_text(other.0)
        )),
    }
}

fn start_session(session_name: &str) -> Result<CONTROLTRACE_HANDLE, WIN32_ERROR> {
    let name = HSTRING::from(session_name);
    let attempt = || {
        let mut handle = CONTROLTRACE_HANDLE::default();
        let mut properties = Properties::new(session_name);
        // SAFETY: `handle` is a valid out-pointer, `name` outlives the call,
        // and `properties` is a correctly sized, writable buffer.
        let status = unsafe { StartTraceW(&raw mut handle, &name, properties.as_mut_ptr()) };
        if status == ERROR_SUCCESS {
            Ok(handle)
        } else {
            Err(status)
        }
    };
    match attempt() {
        // Left behind by a process that died without stopping it.
        Err(ERROR_ALREADY_EXISTS) => {
            let _ = stop_etw_session(session_name);
            attempt()
        }
        other => other,
    }
}

/// What the event callback needs. Owned by the trace thread: allocated
/// before `OpenTraceW`, freed after `ProcessTrace` returns, and only touched
/// by callbacks, which Windows runs serially on that thread.
struct CallbackState {
    known: Vec<String>,
    tracked: HashMap<u32, String>,
    events: Sender<ProcessEvent>,
}

/// Reads one property of an event by name, as raw bytes.
fn tdh_property(record: &EVENT_RECORD, property: &str) -> Option<Vec<u8>> {
    let name: Vec<u16> = property.encode_utf16().chain(std::iter::once(0)).collect();
    let descriptor = [PROPERTY_DATA_DESCRIPTOR {
        PropertyName: name.as_ptr() as u64,
        ArrayIndex: u32::MAX,
        Reserved: 0,
    }];
    let mut size = 0_u32;
    // SAFETY: `record` is the live event Windows passed to the callback;
    // `descriptor` points at `name`, which outlives both calls.
    let status = unsafe { TdhGetPropertySize(record, None, &descriptor, &raw mut size) };
    if status != ERROR_SUCCESS.0 || size == 0 {
        return None;
    }
    let mut buffer = vec![0_u8; size as usize];
    // SAFETY: as above; `buffer` is exactly the size TDH asked for.
    let status = unsafe { TdhGetProperty(record, None, &descriptor, &mut buffer) };
    (status == ERROR_SUCCESS.0).then_some(buffer)
}

fn event_pid(record: &EVENT_RECORD) -> Option<u32> {
    let bytes: [u8; 4] = tdh_property(record, "ProcessID")?
        .get(..4)?
        .try_into()
        .ok()?;
    Some(u32::from_le_bytes(bytes))
}

/// File name from the event's `ImageName` (an NT device path), for a
/// process that could not be opened.
fn event_image_name(record: &EVENT_RECORD) -> Option<String> {
    let bytes = tdh_property(record, "ImageName")?;
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_le_bytes(*pair))
        .take_while(|&unit| unit != 0)
        .collect();
    let path = String::from_utf16_lossy(&units);
    path.rsplit('\\').next().map(str::to_owned)
}

impl CallbackState {
    fn on_event(&mut self, record: &EVENT_RECORD) {
        let header = &record.EventHeader;
        if header.ProviderId != KERNEL_PROCESS {
            return;
        }
        match header.EventDescriptor.Id {
            EVENT_PROCESS_START => {
                let Some(pid) = event_pid(record) else { return };
                if self.tracked.contains_key(&pid) {
                    return; // already known from the startup snapshot
                }
                let Some(executable) = executable_of(pid).or_else(|| event_image_name(record))
                else {
                    return;
                };
                if is_known(&executable, &self.known) {
                    self.tracked.insert(pid, executable.clone());
                    let _ = self
                        .events
                        .send(ProcessEvent::Started(DetectedProcess { pid, executable }));
                }
            }
            EVENT_PROCESS_STOP => {
                let Some(pid) = event_pid(record) else { return };
                if let Some(executable) = self.tracked.remove(&pid) {
                    let _ = self
                        .events
                        .send(ProcessEvent::Stopped(DetectedProcess { pid, executable }));
                }
            }
            _ => {}
        }
    }
}

/// The `EventRecordCallback` Windows calls for every event.
unsafe extern "system" fn on_event_record(record: *mut EVENT_RECORD) {
    // SAFETY: Windows passes a valid EVENT_RECORD for the duration of the
    // callback; `UserContext` is the `Context` given to OpenTraceW, a live
    // `CallbackState` owned by the thread running ProcessTrace, which is the
    // thread this callback runs on. Callbacks never run concurrently.
    unsafe {
        let Some(record) = record.as_ref() else {
            return;
        };
        let Some(state) = record.UserContext.cast::<CallbackState>().as_mut() else {
            return;
        };
        state.on_event(record);
    }
}

#[derive(Debug)]
struct Session {
    control: CONTROLTRACE_HANDLE,
    stopping: Arc<AtomicBool>,
    thread: JoinHandle<()>,
}

/// Watches process starts and stops through ETW. Needs administrator
/// rights; without them `start` fails with "access denied".
#[derive(Debug)]
pub struct EtwWatcher {
    session_name: String,
    session: Option<Session>,
}

impl Default for EtwWatcher {
    fn default() -> Self {
        Self::with_session_name(DEFAULT_SESSION_NAME)
    }
}

impl EtwWatcher {
    /// A watcher using its own session name. Two watchers sharing a name
    /// would stop each other's session, so tests use unique names.
    #[must_use]
    pub fn with_session_name(session_name: impl Into<String>) -> Self {
        Self {
            session_name: session_name.into(),
            session: None,
        }
    }

    #[must_use]
    pub fn session_name(&self) -> &str {
        &self.session_name
    }

    fn fail(&self, reason: String) -> ActionResult {
        ActionResult::fail("watcher_start", reason)
    }
}

impl ProcessWatcher for EtwWatcher {
    fn backend(&self) -> &'static str {
        BACKEND
    }

    fn start(
        &mut self,
        known_executables: &[String],
        events: Sender<ProcessEvent>,
    ) -> ActionResult {
        self.stop();

        let control = match start_session(&self.session_name) {
            Ok(control) => control,
            Err(status) => {
                return self.fail(format!(
                    "StartTraceW({}) failed: {}",
                    self.session_name,
                    win32_error_text(status.0)
                ));
            }
        };
        // From here on, every early return must stop the session again.
        let abandon = |reason: String| {
            let _ = stop_etw_session(&self.session_name);
            self.fail(reason)
        };

        // SAFETY: `control` is the live session just started; no filter
        // descriptor is passed.
        let enabled = unsafe {
            EnableTraceEx2(
                control,
                &KERNEL_PROCESS,
                EVENT_CONTROL_CODE_ENABLE_PROVIDER.0,
                TRACE_LEVEL_INFORMATION,
                KEYWORD_PROCESS,
                0,
                0,
                None,
            )
        };
        if enabled != ERROR_SUCCESS {
            return abandon(format!(
                "EnableTraceEx2(Kernel-Process) failed: {}",
                win32_error_text(enabled.0)
            ));
        }

        // After enabling, so a game starting now is either in the snapshot
        // or in the event stream -- never in neither.
        let tracked = match running_games(known_executables) {
            Ok(tracked) => tracked,
            Err(reason) => return abandon(reason),
        };
        let already_running = tracked.len();

        let state = Box::into_raw(Box::new(CallbackState {
            known: known_executables.to_vec(),
            tracked,
            events: events.clone(),
        }));
        let mut logger_name: Vec<u16> = self
            .session_name
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let mut logfile = EVENT_TRACE_LOGFILEW {
            LoggerName: PWSTR(logger_name.as_mut_ptr()),
            Context: state.cast::<c_void>(),
            ..Default::default()
        };
        logfile.Anonymous1.ProcessTraceMode =
            PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD;
        logfile.Anonymous2.EventRecordCallback = Some(on_event_record);

        // SAFETY: `logfile` is fully initialised; `logger_name` outlives the
        // call; `state` stays allocated until the trace thread frees it.
        let consumer = unsafe { OpenTraceW(&raw mut logfile) };
        if consumer.Value == INVALID_PROCESSTRACE {
            // SAFETY: OpenTraceW failed, so no callback will ever see `state`;
            // it is reclaimed exactly once, here.
            drop(unsafe { Box::from_raw(state) });
            return abandon(format!(
                "OpenTraceW failed: {}",
                std::io::Error::last_os_error()
            ));
        }

        let stopping = Arc::new(AtomicBool::new(false));
        let thread_stopping = Arc::clone(&stopping);
        let session_name = self.session_name.clone();
        let state_address = state as usize;
        let thread = std::thread::Builder::new()
            .name("zerphyx-etw-watcher".to_owned())
            .spawn(move || {
                let handles = [PROCESSTRACE_HANDLE {
                    Value: consumer.Value,
                }];
                // SAFETY: `handles` holds the consumer opened above. Blocks,
                // running callbacks on this thread, until the session stops.
                let status = unsafe { ProcessTrace(&handles, None, None) };
                // SAFETY: closes the consumer handle opened above, once.
                let _ = unsafe { CloseTrace(handles[0]) };
                // SAFETY: ProcessTrace has returned and the consumer is
                // closed, so no callback can run again; `state` was created
                // by Box::into_raw above and is reclaimed exactly once.
                drop(unsafe { Box::from_raw(state_address as *mut CallbackState) });

                if !thread_stopping.load(Ordering::SeqCst) {
                    let _ = events.send(ProcessEvent::Lost {
                        backend: BACKEND,
                        reason: format!(
                            "ETW session {session_name} ended unexpectedly ({})",
                            win32_error_text(status.0)
                        ),
                    });
                }
            });

        match thread {
            Ok(thread) => {
                self.session = Some(Session {
                    control,
                    stopping,
                    thread,
                });
                ActionResult::ok(
                    "watcher_start",
                    format!(
                        "ETW session {} on Kernel-Process; {already_running} watched game(s) already running",
                        self.session_name
                    ),
                )
                .with_new(BACKEND)
            }
            Err(error) => {
                // No thread will run ProcessTrace: stop the session, which
                // also makes the consumer handle useless. `state` leaks here
                // rather than risk a double free; this path needs the OS to
                // refuse a thread.
                abandon(format!("cannot spawn thread: {error}"))
            }
        }
    }

    fn stop(&mut self) {
        if let Some(session) = self.session.take() {
            session.stopping.store(true, Ordering::SeqCst);
            let _ = session.control; // stopped by name below
            let _ = stop_etw_session(&self.session_name);
            let _ = session.thread.join();
        }
    }

    fn is_running(&self) -> bool {
        self.session
            .as_ref()
            .is_some_and(|session| !session.thread.is_finished())
    }
}

impl Drop for EtwWatcher {
    fn drop(&mut self) {
        self.stop();
    }
}
