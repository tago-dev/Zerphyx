//! Process priority mutations, and read-only process queries.
//!
//! Two types because they are two different things: [`ProcessAdapter`]
//! changes the system and is journaled; [`ProcessQuery`] only looks, so it
//! needs no privilege and no rollback.
//!
//! # Process identity
//!
//! PIDs are reused. After a crash or a reboot, a PID recorded in a journal may
//! belong to an unrelated process, and v1's recovery would set *that*
//! process's priority. So the journaled target is not a bare PID but
//! [`ProcessIdentity`]: `"<pid>|<executable>|<creation time>"`.
//!
//! The core binds a bare PID when it detects a game; [`ProcessAdapter::capture`]
//! pins it to the full identity before the plan is journaled (capture runs
//! before `append_all`). Every later step opens the process once, checks all
//! three parts on that handle, and acts through the same handle -- an open
//! handle keeps the PID from being reused in between. A process whose
//! identity no longer matches is treated as gone: nothing is touched.

use std::fmt;

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    ABOVE_NORMAL_PRIORITY_CLASS, BELOW_NORMAL_PRIORITY_CLASS, GetExitCodeProcess, GetPriorityClass,
    GetProcessTimes, HIGH_PRIORITY_CLASS, IDLE_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS, OpenProcess,
    PROCESS_ACCESS_RIGHTS, PROCESS_CREATION_FLAGS, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_INFORMATION, QueryFullProcessImageNameW,
    SetPriorityClass,
};
use windows::core::PWSTR;
use zerphyx_core::{
    ActionResult, DetectedProcess, Mutation, MutationAdapter, MutationKind, MutationValue,
};

use crate::win32_util::{io_error_text, windows_error_text};

/// `GetExitCodeProcess` reports this while the process runs.
const STILL_ACTIVE: u32 = 259;

/// The three facts that together name one process instance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessIdentity {
    pub pid: u32,
    /// File name only, for example `cs2.exe`. Compared case-insensitively.
    pub executable: String,
    /// `GetProcessTimes` creation time, as a raw FILETIME (100 ns since 1601).
    pub created: u64,
}

impl ProcessIdentity {
    /// Parses `"<pid>|<executable>|<created>"`. A file name cannot contain
    /// `|`, so the split is unambiguous.
    #[must_use]
    pub fn parse(target: &str) -> Option<Self> {
        let mut parts = target.split('|');
        let pid = parse_pid(parts.next()?)?;
        let executable = parts.next()?;
        let created = parts.next()?;
        if parts.next().is_some() || executable.is_empty() {
            return None;
        }
        if created.is_empty() || !created.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        Some(Self {
            pid,
            executable: executable.to_owned(),
            created: created.parse().ok()?,
        })
    }

    fn matches(&self, other: &Self) -> bool {
        self.pid == other.pid
            && self.created == other.created
            && self.executable.eq_ignore_ascii_case(&other.executable)
    }
}

impl fmt::Display for ProcessIdentity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}|{}|{}", self.pid, self.executable, self.created)
    }
}

/// Decimal digits only: no sign, no whitespace, no empty string.
fn parse_pid(text: &str) -> Option<u32> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// An open process handle, closed on drop. Leaking one in a long-lived
/// service pins the process object in the kernel long after the game exits.
#[derive(Debug)]
struct ProcessHandle(HANDLE);

impl ProcessHandle {
    fn open(access: PROCESS_ACCESS_RIGHTS, pid: u32) -> Result<Self, String> {
        // SAFETY: plain value arguments. On success the returned handle is
        // owned by the new ProcessHandle and closed exactly once in Drop.
        match unsafe { OpenProcess(access, false, pid) } {
            Ok(handle) if !handle.is_invalid() => Ok(Self(handle)),
            Ok(_) => Err(format!("OpenProcess returned no handle for PID {pid}")),
            Err(error) => Err(format!(
                "OpenProcess failed for PID {pid}: {}",
                windows_error_text(&error)
            )),
        }
    }

    fn priority_class(&self) -> Result<u32, String> {
        // SAFETY: `self.0` is a live handle opened with query access.
        let class = unsafe { GetPriorityClass(self.0) };
        if class == 0 {
            Err(format!("GetPriorityClass failed: {}", last_error_text()))
        } else {
            Ok(class)
        }
    }

    fn set_priority_class(&self, class: u32) -> Result<(), String> {
        // SAFETY: `self.0` is a live handle opened with PROCESS_SET_INFORMATION.
        unsafe { SetPriorityClass(self.0, PROCESS_CREATION_FLAGS(class)) }
            .map_err(|error| format!("SetPriorityClass failed: {}", windows_error_text(&error)))
    }

    fn creation_time(&self) -> Result<u64, String> {
        let (mut created, mut exited, mut kernel, mut user) = Default::default();
        // SAFETY: `self.0` is a live handle with query access; the four
        // out-parameters are valid, writable FILETIMEs on the stack.
        unsafe {
            GetProcessTimes(
                self.0,
                &raw mut created,
                &raw mut exited,
                &raw mut kernel,
                &raw mut user,
            )
        }
        .map_err(|error| format!("GetProcessTimes failed: {}", windows_error_text(&error)))?;
        let created: windows::Win32::Foundation::FILETIME = created;
        Ok((u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime))
    }

    fn executable(&self) -> Result<String, String> {
        let mut buffer = vec![0_u16; 32_768];
        let mut length = u32::try_from(buffer.len()).unwrap_or(u32::MAX);
        // SAFETY: `buffer` is writable for `length` UTF-16 units, and
        // `length` is a valid in/out pointer; Windows writes at most that
        // many units and reports how many it wrote.
        unsafe {
            QueryFullProcessImageNameW(
                self.0,
                PROCESS_NAME_WIN32,
                PWSTR(buffer.as_mut_ptr()),
                &raw mut length,
            )
        }
        .map_err(|error| {
            format!(
                "QueryFullProcessImageNameW failed: {}",
                windows_error_text(&error)
            )
        })?;
        let full = String::from_utf16_lossy(buffer.get(..length as usize).unwrap_or_default());
        Ok(full
            .rsplit(['\\', '/'])
            .next()
            .unwrap_or_default()
            .to_owned())
    }

    fn is_running(&self) -> bool {
        let mut code = 0_u32;
        // SAFETY: `self.0` is a live handle with query access and `code` is a
        // valid out-pointer.
        let ok = unsafe { GetExitCodeProcess(self.0, &raw mut code) }.is_ok();
        // An open handle is not proof of life: a terminated process keeps its
        // object while a handle exists. The exit code is the real answer.
        ok && code == STILL_ACTIVE
    }

    fn identity(&self, pid: u32) -> Result<ProcessIdentity, String> {
        Ok(ProcessIdentity {
            pid,
            executable: self.executable()?,
            created: self.creation_time()?,
        })
    }
}

impl Drop for ProcessHandle {
    fn drop(&mut self) {
        // SAFETY: the handle was returned by OpenProcess, is owned by this
        // value and is closed exactly once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

fn last_error_text() -> String {
    io_error_text(&std::io::Error::last_os_error())
}

/// Opens the process `identity` names, if it is still that same process
/// instance. `Ok(None)` means it is gone or the PID now belongs to something
/// else -- in both cases there is nothing of ours left to touch.
fn open_matching(
    identity: &ProcessIdentity,
    access: PROCESS_ACCESS_RIGHTS,
) -> Result<Option<ProcessHandle>, String> {
    let Ok(process) = ProcessHandle::open(access | PROCESS_QUERY_LIMITED_INFORMATION, identity.pid)
    else {
        return Ok(None);
    };
    if !process.is_running() {
        return Ok(None);
    }
    let live = process.identity(identity.pid)?;
    Ok(live.matches(identity).then_some(process))
}

/// Priority classes a mutation may set. `REALTIME_PRIORITY_CLASS` is
/// deliberately absent: a realtime game process can starve kernel threads and
/// freeze the machine.
fn priority_from_name(name: &str) -> Option<u32> {
    match name {
        "high" => Some(HIGH_PRIORITY_CLASS.0),
        "above_normal" => Some(ABOVE_NORMAL_PRIORITY_CLASS.0),
        "normal" => Some(NORMAL_PRIORITY_CLASS.0),
        "below_normal" => Some(BELOW_NORMAL_PRIORITY_CLASS.0),
        _ => None,
    }
}

/// Classes a journal may ask to restore. Realtime is refused here too: a
/// `before` value comes from a file on disk, and restoring it must not be a
/// way to reach a class `apply` refuses.
fn is_restorable(class: u32) -> bool {
    [
        IDLE_PRIORITY_CLASS.0,
        BELOW_NORMAL_PRIORITY_CLASS.0,
        NORMAL_PRIORITY_CLASS.0,
        ABOVE_NORMAL_PRIORITY_CLASS.0,
        HIGH_PRIORITY_CLASS.0,
    ]
    .contains(&class)
}

fn wanted_priority(mutation: &Mutation) -> Option<u32> {
    match &mutation.after {
        MutationValue::Str(name) => priority_from_name(name),
        // A raw class is accepted only if it is one a name could produce;
        // the C++ adapter took any DWORD, realtime included.
        MutationValue::Dword(raw) => priority_from_name_value(*raw),
        _ => None,
    }
}

fn priority_from_name_value(raw: u32) -> Option<u32> {
    ["high", "above_normal", "normal", "below_normal"]
        .into_iter()
        .filter_map(priority_from_name)
        .find(|&class| class == raw)
}

/// Executes [`MutationKind::ProcessPriority`].
#[derive(Debug, Default)]
pub struct ProcessAdapter;

impl MutationAdapter for ProcessAdapter {
    fn kind(&self) -> MutationKind {
        MutationKind::ProcessPriority
    }

    fn capture(&mut self, mutation: &mut Mutation) -> ActionResult {
        // No game was running when the plan was made. The transaction skips
        // the entry at apply time, but it still passes through capture --
        // failing here would abort the whole activation.
        if mutation.target.is_empty() {
            mutation.before = MutationValue::Absent;
            mutation.existed_before = false;
            return ActionResult::ok(
                "priority_capture",
                "no game process bound; nothing to capture",
            )
            .with_new("noop");
        }

        let pid = match ProcessIdentity::parse(&mutation.target) {
            Some(identity) => identity.pid,
            None => match parse_pid(&mutation.target) {
                Some(pid) => pid,
                None => {
                    return ActionResult::fail(
                        "priority_capture",
                        format!("invalid process target '{}'", mutation.target),
                    );
                }
            },
        };

        let process = match ProcessHandle::open(PROCESS_QUERY_LIMITED_INFORMATION, pid) {
            Ok(process) => process,
            Err(reason) => return ActionResult::fail("priority_capture", reason),
        };
        let identity = match process.identity(pid) {
            Ok(identity) => identity,
            Err(reason) => return ActionResult::fail("priority_capture", reason),
        };
        // Capturing an already-pinned target must still be the same process.
        if let Some(pinned) = ProcessIdentity::parse(&mutation.target)
            && !pinned.matches(&identity)
        {
            return ActionResult::fail(
                "priority_capture",
                format!("PID {pid} is no longer {}", pinned.executable),
            );
        }
        let current = match process.priority_class() {
            Ok(class) => class,
            Err(reason) => return ActionResult::fail("priority_capture", reason),
        };

        // Pin the identity into the target before the journal records it.
        mutation.target = identity.to_string();
        mutation.before = MutationValue::Dword(current);
        mutation.existed_before = true; // a process always has a priority class
        ActionResult::ok(
            "priority_capture",
            format!("{identity} is at priority class {current:#x}"),
        )
        .with_original(current.to_string())
    }

    fn apply(&mut self, mutation: &Mutation) -> ActionResult {
        let Some(identity) = ProcessIdentity::parse(&mutation.target) else {
            return ActionResult::fail(
                "priority_apply",
                format!("'{}' is not a captured process identity", mutation.target),
            );
        };
        let Some(wanted) = wanted_priority(mutation) else {
            return ActionResult::fail("priority_apply", "unsupported priority class requested");
        };

        let process = match open_matching(&identity, PROCESS_SET_INFORMATION) {
            Ok(Some(process)) => process,
            Ok(None) => {
                return ActionResult::fail(
                    "priority_apply",
                    format!("{identity} is no longer running"),
                );
            }
            Err(reason) => return ActionResult::fail("priority_apply", reason),
        };
        if let Err(reason) = process.set_priority_class(wanted) {
            return ActionResult::fail("priority_apply", reason);
        }
        ActionResult::ok(
            "priority_apply",
            format!("{identity} set to priority class {wanted:#x}"),
        )
        .with_new(wanted.to_string())
    }

    fn verify(&mut self, mutation: &Mutation) -> ActionResult {
        let Some(identity) = ProcessIdentity::parse(&mutation.target) else {
            return ActionResult::fail("priority_verify", "invalid process identity");
        };
        let Some(wanted) = wanted_priority(mutation) else {
            return ActionResult::fail("priority_verify", "unsupported priority class requested");
        };

        let process = match open_matching(&identity, PROCESS_QUERY_LIMITED_INFORMATION) {
            Ok(Some(process)) => process,
            // The game exited between apply and verify. Not a failure: there
            // is nothing left to be wrong, and failing would roll back every
            // other mutation in the transaction for nothing.
            Ok(None) => {
                return ActionResult::ok(
                    "priority_verify",
                    format!("{identity} is gone; nothing to verify"),
                )
                .with_new("process_exited");
            }
            Err(reason) => return ActionResult::fail("priority_verify", reason),
        };
        match process.priority_class() {
            Ok(actual) if actual == wanted => {
                ActionResult::ok("priority_verify", "priority class confirmed")
            }
            Ok(actual) => ActionResult::fail(
                "priority_verify",
                format!("expected priority class {wanted:#x} but found {actual:#x}"),
            ),
            Err(reason) => ActionResult::fail("priority_verify", reason),
        }
    }

    fn revert(&mut self, mutation: &Mutation) -> ActionResult {
        // Nothing was bound, so nothing was changed.
        if mutation.target.is_empty() {
            return ActionResult::ok("priority_revert", "no game process was bound")
                .with_new("noop");
        }
        // Without the full identity there is no way to tell the original
        // process from one that reused its PID. Touching it could change an
        // unrelated process, so the rollback is reported incomplete instead.
        let Some(identity) = ProcessIdentity::parse(&mutation.target) else {
            return ActionResult::fail(
                "priority_revert",
                format!(
                    "'{}' carries no process identity; left untouched",
                    mutation.target
                ),
            );
        };
        let previous = match mutation.before {
            MutationValue::Dword(class) if is_restorable(class) => class,
            MutationValue::Dword(class) => {
                return ActionResult::fail(
                    "priority_revert",
                    format!("refusing to restore priority class {class:#x}"),
                );
            }
            _ => return ActionResult::fail("priority_revert", "no captured priority to restore"),
        };

        let process = match open_matching(&identity, PROCESS_SET_INFORMATION) {
            Ok(Some(process)) => process,
            // Gone, or the PID now belongs to another process. Either way the
            // priority we set went with the original; nothing to restore, and
            // the process now at that PID must not be touched.
            Ok(None) => {
                return ActionResult::ok(
                    "priority_revert",
                    format!("{identity} no longer exists; nothing to restore"),
                )
                .with_new("process_exited");
            }
            Err(reason) => return ActionResult::fail("priority_revert", reason),
        };
        if let Err(reason) = process.set_priority_class(previous) {
            return ActionResult::fail("priority_revert", reason);
        }
        ActionResult::ok(
            "priority_revert",
            format!("{identity} restored to priority class {previous:#x}"),
        )
    }
}

/// Read-only process enumeration via Toolhelp.
#[derive(Debug, Default)]
pub struct ProcessQuery;

/// Closes a Toolhelp snapshot on drop.
struct Snapshot(HANDLE);

impl Drop for Snapshot {
    fn drop(&mut self) {
        // SAFETY: the handle came from CreateToolhelp32Snapshot, is owned by
        // this value and is closed exactly once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

fn exe_name(entry: &PROCESSENTRY32W) -> String {
    let length = entry
        .szExeFile
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(entry.szExeFile.len());
    String::from_utf16_lossy(entry.szExeFile.get(..length).unwrap_or_default())
}

/// Every running process, as (PID, executable file name), from one Toolhelp
/// snapshot. Shared by [`ProcessQuery`] and the process watchers.
pub(crate) fn running_processes() -> Result<Vec<DetectedProcess>, String> {
    // SAFETY: plain value arguments; the returned handle is owned by
    // `Snapshot` and closed on drop.
    let snapshot = Snapshot(
        unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }.map_err(|error| {
            format!(
                "CreateToolhelp32Snapshot failed: {}",
                windows_error_text(&error)
            )
        })?,
    );

    let mut entry = PROCESSENTRY32W {
        dwSize: u32::try_from(size_of::<PROCESSENTRY32W>()).unwrap_or(u32::MAX),
        ..Default::default()
    };
    let mut processes = Vec::new();
    // SAFETY: `snapshot.0` is a live snapshot handle and `entry` is a
    // writable PROCESSENTRY32W with dwSize set, as the API requires.
    let mut more = unsafe { Process32FirstW(snapshot.0, &raw mut entry) }.is_ok();
    while more {
        processes.push(DetectedProcess {
            pid: entry.th32ProcessID,
            executable: exe_name(&entry),
        });
        // SAFETY: as above.
        more = unsafe { Process32NextW(snapshot.0, &raw mut entry) }.is_ok();
    }
    Ok(processes)
}

/// The executable file name of a running process, read from the process
/// itself. `None` when it cannot be opened (gone, or protected).
pub(crate) fn executable_of(pid: u32) -> Option<String> {
    ProcessHandle::open(PROCESS_QUERY_LIMITED_INFORMATION, pid)
        .ok()?
        .executable()
        .ok()
}

/// Case-insensitive match of a file name against the watched executables.
pub(crate) fn is_known(executable: &str, known_executables: &[String]) -> bool {
    known_executables
        .iter()
        .any(|known| known.eq_ignore_ascii_case(executable))
}

impl zerphyx_core::ProcessQuery for ProcessQuery {
    fn find_game_process(&self, known_executables: &[String]) -> Option<DetectedProcess> {
        if known_executables.is_empty() {
            return None;
        }
        running_processes()
            .ok()?
            .into_iter()
            .find(|process| is_known(&process.executable, known_executables))
    }

    fn is_process_alive(&self, pid: u32) -> bool {
        ProcessHandle::open(PROCESS_QUERY_LIMITED_INFORMATION, pid)
            .is_ok_and(|process| process.is_running())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_identity_round_trips_through_its_target() {
        let identity = ProcessIdentity {
            pid: 4242,
            executable: "cs2.exe".to_owned(),
            created: 133_456_789_012_345_678,
        };
        let target = identity.to_string();
        assert_eq!(target, "4242|cs2.exe|133456789012345678");
        assert_eq!(ProcessIdentity::parse(&target), Some(identity));
    }

    #[test]
    fn malformed_identities_are_rejected() {
        for bad in [
            "",
            "4242",
            "4242|cs2.exe",
            "4242||1",
            "x|cs2.exe|1",
            "+1|cs2.exe|1",
            "1|cs2.exe|",
            "1|cs2.exe|-5",
            "1|cs2.exe|1|extra",
            "99999999999|cs2.exe|1",
        ] {
            assert!(
                ProcessIdentity::parse(bad).is_none(),
                "{bad:?} was accepted"
            );
        }
    }

    #[test]
    fn identities_match_case_insensitively_on_the_name_only() {
        let a = ProcessIdentity::parse("1|CS2.EXE|7").unwrap();
        assert!(a.matches(&ProcessIdentity::parse("1|cs2.exe|7").unwrap()));
        assert!(!a.matches(&ProcessIdentity::parse("1|cs2.exe|8").unwrap()));
        assert!(!a.matches(&ProcessIdentity::parse("2|cs2.exe|7").unwrap()));
        assert!(!a.matches(&ProcessIdentity::parse("1|other.exe|7").unwrap()));
    }

    #[test]
    fn realtime_is_unreachable() {
        assert_eq!(priority_from_name("realtime"), None);
        assert_eq!(priority_from_name_value(0x100), None); // REALTIME_PRIORITY_CLASS
        assert!(!is_restorable(0x100));
        assert_eq!(priority_from_name_value(HIGH_PRIORITY_CLASS.0), Some(0x80));
    }
}
