//! Registry value mutations.
//!
//! The only adapter that writes to HKLM, and the last one ported for that
//! reason. Targets use the form `RegistryTweak::target_id` produces:
//!
//! ```text
//! HKEY_LOCAL_MACHINE\SOFTWARE\...\Key|ValueName
//! ```
//!
//! The `|` separates the key path from the value name, because a value name
//! may legally contain backslashes and splitting on the last one would
//! corrupt it. A target with more than one `|` is refused as ambiguous.
//!
//! Only `REG_DWORD` and `REG_SZ` are read or written -- the two types
//! [`MutationValue`] can carry back unchanged. Any other type at a target is
//! a refusal, not a guess: overwriting a `REG_BINARY` (or restoring a
//! `REG_EXPAND_SZ` as `REG_SZ`) is a change this journal could not undo.

use windows::Win32::Foundation::{
    ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_SUCCESS, WIN32_ERROR,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_DWORD,
    REG_OPTION_NON_VOLATILE, REG_SAM_FLAGS, REG_SZ, REG_VALUE_TYPE, RegCloseKey, RegCreateKeyExW,
    RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
};
use windows::core::{HSTRING, PCWSTR};
use zerphyx_core::{ActionResult, Mutation, MutationAdapter, MutationKind, MutationValue};

use crate::win32_util::win32_error_text;

/// Left in a per-adapter tweak's key path until a real interface GUID
/// replaces it. Writing it literally would create a bogus key.
const ADAPTER_GUID_PLACEHOLDER: &str = "{adapter_guid}";

/// A value can change size between the size query and the read; retry a
/// few times rather than fail a capture over a race.
const READ_ATTEMPTS: usize = 4;

/// The hives the policy can target. Deliberately no `HKEY_CLASSES_ROOT` or
/// `HKEY_USERS`: the policy has no use for them, and an unknown hive must fail
/// loudly rather than default to something plausible.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hive {
    LocalMachine,
    CurrentUser,
}

impl Hive {
    fn from_name(name: &str) -> Option<Self> {
        match name {
            "HKEY_LOCAL_MACHINE" | "HKLM" => Some(Self::LocalMachine),
            "HKEY_CURRENT_USER" | "HKCU" => Some(Self::CurrentUser),
            _ => None,
        }
    }

    fn root(self) -> HKEY {
        match self {
            Self::LocalMachine => HKEY_LOCAL_MACHINE,
            Self::CurrentUser => HKEY_CURRENT_USER,
        }
    }
}

/// A parsed `hive\sub_key|value_name` target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegistryTarget {
    pub hive: Hive,
    pub sub_key: String,
    pub value_name: String,
}

impl RegistryTarget {
    /// Parses a mutation target. Parsing is where a malformed policy entry
    /// would turn into a write against the wrong key, so it is strict.
    #[must_use]
    pub fn parse(target: &str) -> Option<Self> {
        let (path, value_name) = target.split_once('|')?;
        if value_name.is_empty() || value_name.contains('|') {
            return None;
        }
        let (hive, sub_key) = path.split_once('\\')?;
        if sub_key.is_empty()
            || sub_key.starts_with('\\')
            || sub_key.ends_with('\\')
            || sub_key.contains("\\\\")
            || sub_key.contains(ADAPTER_GUID_PLACEHOLDER)
            || target.contains('\0')
        {
            return None;
        }
        Some(Self {
            hive: Hive::from_name(hive)?,
            sub_key: sub_key.to_owned(),
            value_name: value_name.to_owned(),
        })
    }
}

/// An open registry key, closed on drop.
#[derive(Debug)]
struct RegKey(HKEY);

impl Drop for RegKey {
    fn drop(&mut self) {
        // SAFETY: the key was opened by RegOpenKeyExW / RegCreateKeyExW, is
        // owned by this value and is closed exactly once.
        let _ = unsafe { RegCloseKey(self.0) };
    }
}

fn status_text(status: WIN32_ERROR) -> String {
    win32_error_text(status.0)
}

/// Opens an existing key. `Ok(None)` when the key does not exist.
fn open_key(target: &RegistryTarget, access: REG_SAM_FLAGS) -> Result<Option<RegKey>, String> {
    let sub_key = HSTRING::from(target.sub_key.as_str());
    let mut key = HKEY::default();
    // SAFETY: the root is a predefined hive, `sub_key` is NUL-terminated and
    // outlives the call, and `key` is a valid out-pointer. On success the key
    // is owned by `RegKey`.
    let status = unsafe { RegOpenKeyExW(target.hive.root(), &sub_key, None, access, &raw mut key) };
    match status {
        ERROR_SUCCESS => Ok(Some(RegKey(key))),
        ERROR_FILE_NOT_FOUND => Ok(None),
        other => Err(format!("could not open key: {}", status_text(other))),
    }
}

/// Opens a key for writing, creating it (and its parents) if missing.
fn create_key(target: &RegistryTarget) -> Result<RegKey, String> {
    let sub_key = HSTRING::from(target.sub_key.as_str());
    let mut key = HKEY::default();
    // SAFETY: as in `open_key`; no class, default security, no disposition.
    let status = unsafe {
        RegCreateKeyExW(
            target.hive.root(),
            &sub_key,
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &raw mut key,
            None,
        )
    };
    if status == ERROR_SUCCESS {
        Ok(RegKey(key))
    } else {
        Err(format!("could not create key: {}", status_text(status)))
    }
}

/// Reads the value. `Ok(None)` means absent -- distinct from present and
/// empty, which is the distinction rollback depends on.
fn read_value(target: &RegistryTarget) -> Result<Option<MutationValue>, String> {
    // A missing key means a missing value. Not an error: several policy
    // tweaks target keys Windows only creates on demand.
    let Some(key) = open_key(target, KEY_QUERY_VALUE)? else {
        return Ok(None);
    };
    let name = HSTRING::from(target.value_name.as_str());

    for _ in 0..READ_ATTEMPTS {
        let mut kind = REG_VALUE_TYPE::default();
        let mut size = 0_u32;
        // SAFETY: `key.0` is open with KEY_QUERY_VALUE, `name` outlives the
        // call; a null data pointer asks only for the type and size.
        let status = unsafe {
            RegQueryValueExW(
                key.0,
                &name,
                None,
                Some(&raw mut kind),
                None,
                Some(&raw mut size),
            )
        };
        match status {
            ERROR_SUCCESS => {}
            ERROR_FILE_NOT_FOUND => return Ok(None),
            other => return Err(format!("could not query value: {}", status_text(other))),
        }
        if kind != REG_DWORD && kind != REG_SZ {
            return Err(format!(
                "value has registry type {}, which Zerphyx does not modify",
                kind.0
            ));
        }

        // u16 storage keeps REG_SZ data aligned for UTF-16 and also holds a
        // DWORD; one spare unit leaves room for a missing terminator.
        let mut buffer = vec![0_u16; (size as usize).div_ceil(2) + 1];
        let mut read = size;
        // SAFETY: `buffer` is writable for at least `read` bytes; Windows
        // writes at most that many and reports how many it wrote.
        let status = unsafe {
            RegQueryValueExW(
                key.0,
                &name,
                None,
                Some(&raw mut kind),
                Some(buffer.as_mut_ptr().cast()),
                Some(&raw mut read),
            )
        };
        match status {
            ERROR_SUCCESS => return decode(kind, &buffer, read as usize).map(Some),
            ERROR_MORE_DATA => continue, // grew in between; ask again
            ERROR_FILE_NOT_FOUND => return Ok(None),
            other => return Err(format!("could not read value: {}", status_text(other))),
        }
    }
    Err("value kept changing size while being read".to_owned())
}

fn decode(kind: REG_VALUE_TYPE, buffer: &[u16], bytes: usize) -> Result<MutationValue, String> {
    if kind == REG_DWORD {
        if bytes != 4 {
            return Err(format!("REG_DWORD value is {bytes} bytes long"));
        }
        let low = buffer.first().copied().unwrap_or_default();
        let high = buffer.get(1).copied().unwrap_or_default();
        return Ok(MutationValue::Dword(
            u32::from(low) | (u32::from(high) << 16),
        ));
    }
    if kind == REG_SZ {
        // REG_SZ data is not guaranteed to be NUL-terminated, and may carry
        // more than one terminator. Stop at the first NUL.
        let units = buffer.get(..bytes / 2).unwrap_or_default();
        let end = units
            .iter()
            .position(|&unit| unit == 0)
            .unwrap_or(units.len());
        let text = String::from_utf16(units.get(..end).unwrap_or_default())
            .map_err(|_| "REG_SZ value is not valid UTF-16".to_owned())?;
        return Ok(MutationValue::Str(text));
    }
    Err(format!("unsupported registry type {}", kind.0))
}

fn write_value(target: &RegistryTarget, value: &MutationValue) -> Result<(), String> {
    let (kind, data): (REG_VALUE_TYPE, Vec<u8>) = match value {
        MutationValue::Dword(number) => (REG_DWORD, number.to_le_bytes().to_vec()),
        MutationValue::Str(text) => {
            if text.contains('\0') {
                return Err("string value contains a NUL".to_owned());
            }
            let bytes = text
                .encode_utf16()
                .chain(std::iter::once(0))
                .flat_map(u16::to_le_bytes)
                .collect();
            (REG_SZ, bytes)
        }
        MutationValue::Absent | MutationValue::MultiStr(_) => {
            return Err(format!("cannot write {}", value.describe()));
        }
    };

    let key = create_key(target)?;
    let name = HSTRING::from(target.value_name.as_str());
    // SAFETY: `key.0` is open with KEY_SET_VALUE; `name` and `data` outlive
    // the call and `data` is exactly the bytes of the declared type.
    let status = unsafe { RegSetValueExW(key.0, &name, None, kind, Some(&data)) };
    if status == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(format!("could not write value: {}", status_text(status)))
    }
}

/// Deletes the value. A missing key or value is already the desired state.
fn delete_value(target: &RegistryTarget) -> Result<(), String> {
    let Some(key) = open_key(target, KEY_SET_VALUE)? else {
        return Ok(());
    };
    let name = HSTRING::from(target.value_name.as_str());
    // SAFETY: `key.0` is open with KEY_SET_VALUE and `name` outlives the call.
    let status = unsafe { RegDeleteValueW(key.0, &name) };
    match status {
        ERROR_SUCCESS | ERROR_FILE_NOT_FOUND => Ok(()),
        other => Err(format!("could not delete value: {}", status_text(other))),
    }
}

/// Executes [`MutationKind::RegistryValue`].
#[derive(Debug, Default)]
pub struct RegistryAdapter;

fn parsed(mutation: &Mutation, action: &str) -> Result<RegistryTarget, ActionResult> {
    RegistryTarget::parse(&mutation.target).ok_or_else(|| {
        ActionResult::fail(action, format!("malformed target '{}'", mutation.target))
    })
}

impl MutationAdapter for RegistryAdapter {
    fn kind(&self) -> MutationKind {
        MutationKind::RegistryValue
    }

    fn capture(&mut self, mutation: &mut Mutation) -> ActionResult {
        let target = match parsed(mutation, "registry_capture") {
            Ok(target) => target,
            Err(failure) => return failure,
        };
        match read_value(&target) {
            Ok(Some(value)) => {
                let shown = value.describe();
                mutation.before = value;
                mutation.existed_before = true;
                ActionResult::ok("registry_capture", format!("{} = {shown}", mutation.target))
                    .with_original(shown)
            }
            Ok(None) => {
                mutation.before = MutationValue::Absent;
                mutation.existed_before = false;
                ActionResult::ok(
                    "registry_capture",
                    format!("{} does not exist", mutation.target),
                )
                .with_original(MutationValue::Absent.describe())
            }
            Err(reason) => ActionResult::fail(
                "registry_capture",
                format!("could not read {}: {reason}", mutation.target),
            ),
        }
    }

    fn apply(&mut self, mutation: &Mutation) -> ActionResult {
        let target = match parsed(mutation, "registry_apply") {
            Ok(target) => target,
            Err(failure) => return failure,
        };
        match write_value(&target, &mutation.after) {
            Ok(()) => {
                let shown = mutation.after.describe();
                ActionResult::ok("registry_apply", format!("{} = {shown}", mutation.target))
                    .with_new(shown)
            }
            Err(reason) => ActionResult::fail(
                "registry_apply",
                format!("could not write {}: {reason}", mutation.target),
            ),
        }
    }

    fn verify(&mut self, mutation: &Mutation) -> ActionResult {
        let target = match parsed(mutation, "registry_verify") {
            Ok(target) => target,
            Err(failure) => return failure,
        };
        match read_value(&target) {
            Ok(Some(actual)) if actual == mutation.after => {
                ActionResult::ok("registry_verify", format!("{} confirmed", mutation.target))
            }
            Ok(actual) => ActionResult::fail(
                "registry_verify",
                format!(
                    "{} reads back as {}, expected {}",
                    mutation.target,
                    actual.unwrap_or_default().describe(),
                    mutation.after.describe()
                ),
            ),
            Err(reason) => ActionResult::fail(
                "registry_verify",
                format!("could not read back {}: {reason}", mutation.target),
            ),
        }
    }

    fn revert(&mut self, mutation: &Mutation) -> ActionResult {
        let target = match parsed(mutation, "registry_revert") {
            Ok(target) => target,
            Err(failure) => return failure,
        };

        // The distinction the whole rollback model rests on. If the value did
        // not exist before, restoring means DELETING it -- writing a plausible
        // default instead would leave debris that looks like a successful
        // rollback.
        if !mutation.existed_before {
            return match delete_value(&target) {
                Ok(()) => {
                    ActionResult::ok("registry_revert", format!("{} removed", mutation.target))
                        .with_new(MutationValue::Absent.describe())
                }
                Err(reason) => ActionResult::fail(
                    "registry_revert",
                    format!("could not delete {}: {reason}", mutation.target),
                ),
            };
        }

        match write_value(&target, &mutation.before) {
            Ok(()) => {
                let shown = mutation.before.describe();
                ActionResult::ok(
                    "registry_revert",
                    format!("{} restored to {shown}", mutation.target),
                )
                .with_new(shown)
            }
            Err(reason) => ActionResult::fail(
                "registry_revert",
                format!("could not restore {}: {reason}", mutation.target),
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets_parse_into_hive_key_and_value() {
        let parsed =
            RegistryTarget::parse(r"HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Windows|SomeValue")
                .unwrap();
        assert_eq!(parsed.hive, Hive::LocalMachine);
        assert_eq!(parsed.sub_key, r"SOFTWARE\Microsoft\Windows");
        assert_eq!(parsed.value_name, "SomeValue");

        let short = RegistryTarget::parse(r"HKCU\Software\App|V").unwrap();
        assert_eq!(short.hive, Hive::CurrentUser);
    }

    #[test]
    fn a_value_name_containing_a_backslash_survives_parsing() {
        // Splitting on the last backslash instead of the pipe would corrupt
        // this into a write against the wrong key.
        let parsed = RegistryTarget::parse(r"HKEY_CURRENT_USER\Software\App|Odd\Name").unwrap();
        assert_eq!(parsed.sub_key, r"Software\App");
        assert_eq!(parsed.value_name, r"Odd\Name");
    }

    #[test]
    fn malformed_targets_are_rejected() {
        for bad in [
            "no pipe here",
            "HKEY_LOCAL_MACHINE|OnlyValue",
            r"BOGUS_HIVE\Key|Value",
            r"HKEY_CLASSES_ROOT\Key|Value",
            "|Value",
            r"HKLM\Key|",
            r"HKLM\|Value",
            r"HKLM\Key\|Value",
            r"HKLM\\Key|Value",
            r"HKLM\A\\B|Value",
            r"HKLM\Key|Val|ue",
            "HKLM\\Key|Va\0lue",
            r"HKLM\SYSTEM\Interfaces\{adapter_guid}|TcpAckFrequency",
        ] {
            assert!(RegistryTarget::parse(bad).is_none(), "{bad:?} was accepted");
        }
    }

    #[test]
    fn dword_and_string_data_decode() {
        assert_eq!(
            decode(REG_DWORD, &[0x5678, 0x1234], 4),
            Ok(MutationValue::Dword(0x1234_5678))
        );
        assert!(decode(REG_DWORD, &[1, 0, 0], 6).is_err());

        let text: Vec<u16> = "High\0\0".encode_utf16().collect();
        assert_eq!(decode(REG_SZ, &text, 12), Ok(MutationValue::from("High")));
        // Not NUL-terminated on disk.
        let bare: Vec<u16> = "Hi".encode_utf16().collect();
        assert_eq!(decode(REG_SZ, &bare, 4), Ok(MutationValue::from("Hi")));
        assert_eq!(decode(REG_SZ, &[], 0), Ok(MutationValue::from("")));
    }
}
