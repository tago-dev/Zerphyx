//! The live state the crash gate mutates, and an independent reader for it.

use std::ptr;

use windows::Win32::Foundation::{
    CloseHandle, ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, HLOCAL, LocalFree,
};
use windows::Win32::System::Power::PowerGetActiveScheme;
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_DWORD, REG_OPTION_NON_VOLATILE,
    REG_SZ, REG_VALUE_TYPE, RegCloseKey, RegCreateKeyExW, RegDeleteKeyW, RegDeleteTreeW,
    RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
};
use windows::Win32::System::Threading::{
    GetPriorityClass, NORMAL_PRIORITY_CLASS, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_SET_INFORMATION, SetPriorityClass,
};
use windows::core::{GUID, HSTRING, PCWSTR};

/// Under HKCU so the gate runs unelevated. Shares its parent with the
/// registry adapter's tests, and removes the parent once it is empty.
const PARENT: &str = r"Software\ZerphyxTest";
const SUB_KEY: &str = r"Software\ZerphyxTest\CrashHarness";
const KEY_PATH: &str = r"HKEY_CURRENT_USER\Software\ZerphyxTest\CrashHarness";

pub const EXISTING_DWORD: &str = "ExistingDword";
pub const EXISTING_TEXT: &str = "ExistingText";
pub const ABSENT_VALUE: &str = "AbsentValue";

pub const BASELINE_DWORD: u32 = 20;
pub const BASELINE_TEXT: &str = "baseline";

/// `HKEY_CURRENT_USER\...\CrashHarness|<value_name>`.
#[must_use]
pub fn target(value_name: &str) -> String {
    format!("{KEY_PATH}|{value_name}")
}

/// True for exactly the registry targets the gate's plan contains.
#[must_use]
pub fn is_scratch_target(target: &str) -> bool {
    [EXISTING_DWORD, EXISTING_TEXT, ABSENT_VALUE]
        .iter()
        .any(|name| target == self::target(name))
}

struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: opened by RegOpenKeyExW / RegCreateKeyExW, closed once.
        let _ = unsafe { RegCloseKey(self.0) };
    }
}

fn read_registry(value_name: &str) -> String {
    let sub_key = HSTRING::from(SUB_KEY);
    let mut raw = HKEY::default();
    // SAFETY: predefined root, NUL-terminated string, valid out-pointer.
    if unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            &sub_key,
            None,
            KEY_QUERY_VALUE,
            &raw mut raw,
        )
    } != ERROR_SUCCESS
    {
        return "no-key".to_owned();
    }
    let key = Key(raw);
    let name = HSTRING::from(value_name);

    let mut kind = REG_VALUE_TYPE::default();
    let mut buffer = [0_u16; 256];
    let mut size = u32::try_from(size_of_val(&buffer)).unwrap_or(0);
    // SAFETY: `buffer` is writable for `size` bytes; Windows writes at most
    // that many and reports how many.
    let status = unsafe {
        RegQueryValueExW(
            key.0,
            &name,
            None,
            Some(&raw mut kind),
            Some(buffer.as_mut_ptr().cast()),
            Some(&raw mut size),
        )
    };
    if status == ERROR_FILE_NOT_FOUND {
        return "absent".to_owned();
    }
    if status != ERROR_SUCCESS {
        return format!("unreadable({})", status.0);
    }

    let units = buffer.get(..size as usize / 2).unwrap_or_default();
    if kind == REG_DWORD && size == 4 {
        let low = u32::from(units.first().copied().unwrap_or_default());
        let high = u32::from(units.get(1).copied().unwrap_or_default());
        format!("dword:{}", low | (high << 16))
    } else if kind == REG_SZ {
        let end = units.iter().position(|&u| u == 0).unwrap_or(units.len());
        format!(
            "sz:{}",
            String::from_utf16_lossy(units.get(..end).unwrap_or_default())
        )
    } else {
        format!("unexpected-type({})", kind.0)
    }
}

fn read_priority(pid: u32) -> String {
    // SAFETY: plain values; the handle is closed below.
    let Ok(process) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) })
    else {
        return "no-process".to_owned();
    };
    // SAFETY: live handle with query access.
    let class = unsafe { GetPriorityClass(process) };
    // SAFETY: opened above, closed once.
    let _ = unsafe { CloseHandle(process) };
    if class == 0 {
        "unreadable".to_owned()
    } else {
        format!("{class:#x}")
    }
}

/// The active power scheme as a lowercase GUID, read without the adapter.
#[must_use]
pub fn active_power_scheme() -> String {
    let mut active: *mut GUID = ptr::null_mut();
    // SAFETY: valid out-pointer; the LocalAlloc'd result is freed below.
    if unsafe { PowerGetActiveScheme(None, &raw mut active) } != ERROR_SUCCESS || active.is_null() {
        return "unreadable".to_owned();
    }
    // SAFETY: non-null, points at the GUID Windows allocated.
    let guid = unsafe { *active };
    // SAFETY: allocated by PowerGetActiveScheme, freed once after last use.
    unsafe { LocalFree(Some(HLOCAL(active.cast()))) };
    format!("{:032x}", guid.to_u128())
}

/// A canonical, comparable rendering of every piece of state the plan can
/// touch. Equality of two probes IS the gate's definition of
/// "bit-identical". (The timer is not probed: Windows offers no documented
/// read-back, and a period dies with the process that held it.)
#[must_use]
pub fn probe(priority_pid: u32) -> String {
    format!(
        "{EXISTING_DWORD}={}\n{EXISTING_TEXT}={}\n{ABSENT_VALUE}={}\nPriority={}\nPower={}\n",
        read_registry(EXISTING_DWORD),
        read_registry(EXISTING_TEXT),
        read_registry(ABSENT_VALUE),
        read_priority(priority_pid),
        active_power_scheme(),
    )
}

/// Puts the scratch state back to baseline. Run before every iteration, so
/// each kill point starts from the same world.
pub fn reset_baseline(priority_pid: u32) -> Result<(), String> {
    let sub_key = HSTRING::from(SUB_KEY);
    let mut raw = HKEY::default();
    // SAFETY: predefined root, NUL-terminated string, valid out-pointer.
    let created = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            &sub_key,
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &raw mut raw,
            None,
        )
    };
    if created != ERROR_SUCCESS {
        return Err(format!("RegCreateKeyExW failed: {}", created.0));
    }
    let key = Key(raw);

    let dword = BASELINE_DWORD.to_le_bytes();
    let text: Vec<u8> = BASELINE_TEXT
        .encode_utf16()
        .chain(std::iter::once(0))
        .flat_map(u16::to_le_bytes)
        .collect();
    for (name, kind, data) in [
        (EXISTING_DWORD, REG_DWORD, &dword[..]),
        (EXISTING_TEXT, REG_SZ, &text[..]),
    ] {
        let name = HSTRING::from(name);
        // SAFETY: open key with KEY_SET_VALUE; `data` matches `kind`.
        let status = unsafe { RegSetValueExW(key.0, &name, None, kind, Some(data)) };
        if status != ERROR_SUCCESS {
            return Err(format!("RegSetValueExW failed: {}", status.0));
        }
    }
    let absent = HSTRING::from(ABSENT_VALUE);
    // SAFETY: open key with KEY_SET_VALUE.
    let deleted = unsafe { RegDeleteValueW(key.0, &absent) };
    if deleted != ERROR_SUCCESS && deleted != ERROR_FILE_NOT_FOUND {
        return Err(format!("RegDeleteValueW failed: {}", deleted.0));
    }

    // SAFETY: plain values; the handle is closed below.
    let process = unsafe { OpenProcess(PROCESS_SET_INFORMATION, false, priority_pid) }
        .map_err(|error| format!("OpenProcess failed: {error}"))?;
    // SAFETY: live handle with PROCESS_SET_INFORMATION.
    let set = unsafe { SetPriorityClass(process, NORMAL_PRIORITY_CLASS) };
    // SAFETY: opened above, closed once.
    let _ = unsafe { CloseHandle(process) };
    set.map_err(|error| format!("SetPriorityClass failed: {error}"))
}

/// Deletes the scratch key, and its parent once nothing else uses it.
pub fn remove_scratch_key() {
    let sub_key = HSTRING::from(SUB_KEY);
    let parent = HSTRING::from(PARENT);
    // SAFETY: deletes only the gate's own keys; failure means nothing to do.
    // RegDeleteKeyW refuses a parent that still has children.
    unsafe {
        let _ = RegDeleteTreeW(HKEY_CURRENT_USER, &sub_key);
        let _ = RegDeleteKeyW(HKEY_CURRENT_USER, &sub_key);
        let _ = RegDeleteKeyW(HKEY_CURRENT_USER, &parent);
    }
}
