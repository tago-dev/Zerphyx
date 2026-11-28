//! `%ProgramData%\Zerphyx` and the ACL that keeps journals trustworthy.
//!
//! Recovery runs as LocalSystem and writes `HKLM` from what a journal says,
//! so a user process must not be able to create or alter a journal
//! (SECURITY.md). `%ProgramData%` lets any user create subfolders, so the
//! folder gets an explicit, protected DACL:
//!
//! ```text
//! O:BA  D:P (A;OICI;FA;;;SY) (A;OICI;FA;;;BA) (A;OICI;0x1200a9;;;BU)
//! ```
//!
//! `SYSTEM` and `Administrators` full control, `Users` read and list (the UI
//! may read history), inherited by everything created inside. Protected, so
//! nothing from `%ProgramData%` (`CREATOR OWNER`, "Users may create") leaks
//! in.
//!
//! Two attacks shape the code, both possible because any user can create
//! `%ProgramData%\Zerphyx` before the service does:
//!
//! * **Squatting.** The creator owns the folder, and an owner can always
//!   rewrite the DACL. So securing also makes `Administrators` the owner.
//! * **Junctions.** If `Zerphyx` is a junction to, say, `C:\Windows\System32`,
//!   a path-based `SetNamedSecurityInfoW` follows it and rewrites the
//!   *target's* ACL. So the folder is opened with
//!   `FILE_FLAG_OPEN_REPARSE_POINT`, refused if it is a reparse point, and
//!   secured through that same handle -- there is no path left to swap
//!   between the check and the change.
//!
//! The service applies this at start (R3) and the installer at install
//! (R5). `FileJournal` does not: its tests use temp folders an unelevated
//! user cannot hand to `Administrators`.

use std::fs::{File, OpenOptions};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{ERROR_SUCCESS, HANDLE, HLOCAL, LocalFree};
use windows::Win32::Security::Authorization::{
    ConvertSecurityDescriptorToStringSecurityDescriptorW,
    ConvertStringSecurityDescriptorToSecurityDescriptorW, GetSecurityInfo, SDDL_REVISION_1,
    SE_FILE_OBJECT, SetSecurityInfo,
};
use windows::Win32::Security::{
    ACL, DACL_SECURITY_INFORMATION, GetSecurityDescriptorDacl, GetSecurityDescriptorOwner,
    OBJECT_SECURITY_INFORMATION, OWNER_SECURITY_INFORMATION, PROTECTED_DACL_SECURITY_INFORMATION,
    PSECURITY_DESCRIPTOR, PSID,
};
use windows::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    READ_CONTROL, WRITE_DAC, WRITE_OWNER,
};
use windows::core::{BOOL, HSTRING, PWSTR};

use crate::file_journal::program_data;
use crate::win32_util::{win32_error_text, windows_error_text};

/// The DACL every Zerphyx data folder carries. `0x1200a9` is
/// `FILE_GENERIC_READ | FILE_GENERIC_EXECUTE`: read, list and traverse.
pub const DATA_DACL_SDDL: &str = "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;0x1200a9;;;BU)";

/// Owner and DACL together, as applied.
const DATA_SDDL: &str = "O:BAD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;0x1200a9;;;BU)";

/// Who owns a secured folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Owner {
    /// `BUILTIN\Administrators` -- what the service and installer use, so a
    /// user who created the folder first loses control of it. Needs
    /// elevation.
    Administrators,
    /// Leave the owner as it is: only the DACL changes. For tests on folders
    /// an unelevated user owns.
    Keep,
}

/// `%ProgramData%\Zerphyx`.
#[must_use]
pub fn data_root() -> PathBuf {
    program_data().join("Zerphyx")
}

/// A security descriptor built from SDDL, freed on drop. Shared with the
/// pipe server, which needs the same conversion.
pub(crate) struct Descriptor(pub(crate) PSECURITY_DESCRIPTOR);

impl Descriptor {
    pub(crate) fn from_sddl(sddl: &str) -> Result<Self, String> {
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        // SAFETY: `sddl` outlives the call; on success Windows stores a
        // LocalAlloc'd descriptor, owned and freed by `Descriptor`.
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                &HSTRING::from(sddl),
                SDDL_REVISION_1,
                &raw mut descriptor,
                None,
            )
        }
        .map_err(|error| format!("invalid SDDL {sddl}: {}", windows_error_text(&error)))?;
        Ok(Self(descriptor))
    }

    fn owner(&self) -> Result<PSID, String> {
        let mut owner = PSID::default();
        let mut defaulted = BOOL::default();
        // SAFETY: `self.0` is a valid descriptor; the returned SID points
        // into it and is used only while `self` lives.
        unsafe { GetSecurityDescriptorOwner(self.0, &raw mut owner, &raw mut defaulted) }
            .map_err(|error| windows_error_text(&error))?;
        Ok(owner)
    }

    fn dacl(&self) -> Result<*const ACL, String> {
        let mut present = BOOL::default();
        let mut defaulted = BOOL::default();
        let mut dacl: *mut ACL = std::ptr::null_mut();
        // SAFETY: as in `owner`; the ACL points into the descriptor.
        unsafe {
            GetSecurityDescriptorDacl(self.0, &raw mut present, &raw mut dacl, &raw mut defaulted)
        }
        .map_err(|error| windows_error_text(&error))?;
        // A null DACL grants everyone everything; never apply one.
        if present.as_bool() && !dacl.is_null() {
            Ok(dacl.cast_const())
        } else {
            Err("the descriptor has no DACL".to_owned())
        }
    }
}

impl Drop for Descriptor {
    fn drop(&mut self) {
        // SAFETY: allocated by ConvertStringSecurityDescriptor... or
        // GetSecurityInfo with LocalAlloc, and freed exactly once.
        unsafe { LocalFree(Some(HLOCAL(self.0.0))) };
    }
}

/// Opens a directory itself -- never what it points to -- with `access`.
fn open_directory(path: &Path, access: u32) -> Result<File, String> {
    let directory = OpenOptions::new()
        .access_mode(access)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0 | FILE_FLAG_OPEN_REPARSE_POINT.0)
        .open(path)
        .map_err(|error| format!("cannot open {}: {error}", path.display()))?;
    let metadata = directory
        .metadata()
        .map_err(|error| format!("cannot inspect {}: {error}", path.display()))?;
    if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
        return Err(format!(
            "{} is a junction or symbolic link; refusing to secure it, since \
             that would change the ACL of whatever it points to",
            path.display()
        ));
    }
    if !metadata.is_dir() {
        return Err(format!("{} is not a directory", path.display()));
    }
    Ok(directory)
}

/// Applies the Zerphyx data DACL (and owner) to the directory at `path`.
pub fn secure_directory(path: &Path, owner: Owner) -> Result<(), String> {
    let mut access = READ_CONTROL.0 | WRITE_DAC.0;
    let mut what: OBJECT_SECURITY_INFORMATION =
        DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION;
    if owner == Owner::Administrators {
        access |= WRITE_OWNER.0;
        what |= OWNER_SECURITY_INFORMATION;
    }
    let directory = open_directory(path, access)?;
    let descriptor = Descriptor::from_sddl(DATA_SDDL)?;
    let dacl = descriptor.dacl()?;
    let new_owner = match owner {
        Owner::Administrators => Some(descriptor.owner()?),
        Owner::Keep => None,
    };

    // SAFETY: the handle is the open directory (not a reparse point, checked
    // above) with the access `what` needs; the owner SID and DACL point into
    // `descriptor`, alive for the call.
    let status = unsafe {
        SetSecurityInfo(
            HANDLE(directory.as_raw_handle()),
            SE_FILE_OBJECT,
            what,
            new_owner,
            None,
            Some(dacl),
            None,
        )
    };
    if status != ERROR_SUCCESS {
        return Err(format!(
            "cannot secure {}: {}",
            path.display(),
            win32_error_text(status.0)
        ));
    }
    Ok(())
}

/// The directory's owner and DACL as SDDL, read back from the handle -- how
/// callers and tests confirm what [`secure_directory`] applied.
pub fn directory_sddl(path: &Path) -> Result<String, String> {
    let directory = open_directory(path, READ_CONTROL.0)?;
    let what = OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION;
    let mut raw = PSECURITY_DESCRIPTOR::default();
    // SAFETY: the handle is open with READ_CONTROL; on success Windows
    // stores a LocalAlloc'd descriptor, owned by `Descriptor` below.
    let status = unsafe {
        GetSecurityInfo(
            HANDLE(directory.as_raw_handle()),
            SE_FILE_OBJECT,
            what,
            None,
            None,
            None,
            None,
            Some(&raw mut raw),
        )
    };
    if status != ERROR_SUCCESS {
        return Err(format!(
            "cannot read the ACL of {}: {}",
            path.display(),
            win32_error_text(status.0)
        ));
    }
    let descriptor = Descriptor(raw);

    let mut text = PWSTR::null();
    // SAFETY: `descriptor.0` is valid; the string is LocalAlloc'd and freed
    // right after it is copied.
    unsafe {
        ConvertSecurityDescriptorToStringSecurityDescriptorW(
            descriptor.0,
            SDDL_REVISION_1,
            what,
            &raw mut text,
            None,
        )
    }
    .map_err(|error| windows_error_text(&error))?;
    // SAFETY: `text` is the NUL-terminated string Windows just allocated.
    let sddl = unsafe { text.to_string() }.unwrap_or_default();
    // SAFETY: allocated by the call above, freed once after its last use.
    unsafe { LocalFree(Some(HLOCAL(text.0.cast()))) };
    Ok(sddl)
}

/// True when `sddl` carries exactly the Zerphyx data DACL: protected, and
/// the three expected entries, in any order Windows chooses to print them.
#[must_use]
pub fn has_data_dacl(sddl: &str) -> bool {
    let Some(dacl) = sddl.split_once("D:").map(|(_, dacl)| dacl) else {
        return false;
    };
    let Some(open) = dacl.find('(') else {
        return false;
    };
    let (flags, entries) = dacl.split_at(open);
    let mut found: Vec<&str> = entries
        .trim_end_matches(')')
        .trim_start_matches('(')
        .split(")(")
        .collect();
    found.sort_unstable();
    let mut wanted = vec!["A;OICI;FA;;;SY", "A;OICI;FA;;;BA", "A;OICI;0x1200a9;;;BU"];
    wanted.sort_unstable();
    flags.contains('P') && found == wanted
}

/// What the service runs at start: creates `%ProgramData%\Zerphyx` and its
/// `journal` folder, makes `Administrators` the owner of both, applies the
/// data DACL to both, and returns the journal folder. Needs elevation.
///
/// Both folders are secured explicitly rather than relying on inheritance:
/// a `journal` folder created before this ran (by an older build, or by
/// someone else) would otherwise keep whatever ACL it was created with.
pub fn prepare_data_directory() -> Result<PathBuf, String> {
    prepare_data_directory_at(&data_root())
}

/// [`prepare_data_directory`] for an arbitrary root; lets the elevated
/// tests work in a temp folder.
pub fn prepare_data_directory_at(root: &Path) -> Result<PathBuf, String> {
    std::fs::create_dir_all(root)
        .map_err(|error| format!("cannot create {}: {error}", root.display()))?;
    secure_directory(root, Owner::Administrators)?;
    let journal = root.join("journal");
    std::fs::create_dir_all(&journal)
        .map_err(|error| format!("cannot create {}: {error}", journal.display()))?;
    secure_directory(&journal, Owner::Administrators)?;
    Ok(journal)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_expected_dacl_is_recognised_in_any_order() {
        assert!(has_data_dacl(DATA_SDDL));
        assert!(has_data_dacl(
            "O:BAD:PAI(A;OICI;0x1200a9;;;BU)(A;OICI;FA;;;BA)(A;OICI;FA;;;SY)"
        ));
    }

    #[test]
    fn anything_else_is_not_the_data_dacl() {
        for sddl in [
            "",
            "O:BA",
            // not protected: would inherit %ProgramData%'s "Users may create"
            "D:(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;0x1200a9;;;BU)",
            // Users may write
            "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FA;;;BU)",
            // an extra entry
            "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;0x1200a9;;;BU)(A;;FA;;;WD)",
            // one missing
            "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)",
        ] {
            assert!(!has_data_dacl(sddl), "{sddl:?} was accepted");
        }
    }

    #[test]
    fn the_data_root_is_under_program_data() {
        let root = data_root();
        assert!(root.ends_with("Zerphyx"), "{}", root.display());
        assert!(root.is_absolute());
    }
}
