//! The Win32 reads behind [`verify_client`]: `WinVerifyTrust` on the
//! client's image, and the primary signer's public key from the state it
//! leaves. Read-only; nothing is added to any certificate store.

use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::Path;

use windows::Win32::Foundation::{HANDLE, HWND};
use windows::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};
use windows::Win32::Security::WinTrust::{
    WINTRUST_ACTION_GENERIC_VERIFY_V2, WINTRUST_DATA, WINTRUST_DATA_0, WINTRUST_FILE_INFO,
    WTD_CACHE_ONLY_URL_RETRIEVAL, WTD_CHOICE_FILE, WTD_REVOCATION_CHECK_NONE, WTD_REVOKE_NONE,
    WTD_STATEACTION_CLOSE, WTD_STATEACTION_VERIFY, WTD_UI_NONE, WTHelperGetProvCertFromChain,
    WTHelperGetProvSignerFromChain, WTHelperProvDataFromStateData, WinVerifyTrust,
};
use windows::core::{HSTRING, PCWSTR};

use crate::signature::{KeyPin, SignatureRefusal, SignatureReport, judge_signature};
use crate::win::process_image;

/// `FILE_SHARE_READ`: others may read the image while it is checked, but
/// not write, rename or delete it.
const FILE_SHARE_READ: u32 = 0x1;

/// Checks that process `pid`, a pipe client, runs an image signed by one of
/// `trusted` ([`judge_signature`]).
///
/// The image is the file the process was started from, as Windows reports
/// it by path. It is held open against writes and renames while it is
/// checked; a running image cannot be overwritten in place anyway.
pub fn verify_client(pid: u32, trusted: &[KeyPin]) -> Result<(), SignatureRefusal> {
    let image = process_image(pid).map_err(SignatureRefusal::Query)?;
    verify_file(Path::new(&image), trusted)
}

/// [`judge_signature`] on the file at `path`.
pub fn verify_file(path: &Path, trusted: &[KeyPin]) -> Result<(), SignatureRefusal> {
    judge_signature(&signature_of_file(path)?, trusted)
}

/// What Windows reports about the embedded Authenticode signature of the
/// file at `path`. Revocation is not checked and nothing is fetched from
/// the network: a self-signed key has nowhere to publish revocation, and
/// the service must not wait on a URL while a client connects. A pin is
/// withdrawn by removing it from the signer list instead.
pub fn signature_of_file(path: &Path) -> Result<SignatureReport, SignatureRefusal> {
    let file = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(path)
        .map_err(|error| {
            SignatureRefusal::Query(format!("cannot open {}: {error}", path.display()))
        })?;
    let wide = HSTRING::from(path);

    let mut file_info = WINTRUST_FILE_INFO {
        cbStruct: size_u32::<WINTRUST_FILE_INFO>(),
        pcwszFilePath: PCWSTR(wide.as_ptr()),
        hFile: HANDLE(file.as_raw_handle()),
        pgKnownSubject: std::ptr::null_mut(),
    };
    let mut data = WINTRUST_DATA {
        cbStruct: size_u32::<WINTRUST_DATA>(),
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: WTD_REVOKE_NONE,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 {
            pFile: &raw mut file_info,
        },
        dwStateAction: WTD_STATEACTION_VERIFY,
        dwProvFlags: WTD_CACHE_ONLY_URL_RETRIEVAL | WTD_REVOCATION_CHECK_NONE,
        ..Default::default()
    };
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;

    // SAFETY: `data` is a fully initialized WINTRUST_DATA whose `pFile`
    // points at `file_info`, whose path and handle (`wide`, `file`) outlive
    // both calls below. WTD_UI_NONE: no window is ever shown.
    let trust = unsafe { WinVerifyTrust(HWND::default(), &raw mut action, (&raw mut data).cast()) };
    // SAFETY: `hWVTStateData` is what the VERIFY call above left, read
    // before the CLOSE call below releases it.
    let (chain_errors, signer) = unsafe { primary_signer(data.hWVTStateData) };

    data.dwStateAction = WTD_STATEACTION_CLOSE;
    // SAFETY: as above; CLOSE releases the state VERIFY allocated, and is
    // required whatever VERIFY returned.
    let _ = unsafe { WinVerifyTrust(HWND::default(), &raw mut action, (&raw mut data).cast()) };
    drop(file);

    Ok(SignatureReport {
        trust: trust.cast_unsigned(),
        chain_errors,
        signer,
    })
}

/// The primary signer's chain status and key pin, from `WinVerifyTrust`'s
/// state; `(0, None)` where a step has nothing to read.
///
/// # Safety
///
/// `state` is null or the live `hWVTStateData` of a `WTD_STATEACTION_VERIFY`
/// call that has not been closed yet.
unsafe fn primary_signer(state: HANDLE) -> (u32, Option<KeyPin>) {
    if state.0.is_null() {
        return (0, None);
    }
    // SAFETY: per this function's contract; the helpers return pointers
    // into that state, or null, and every pointer is checked before it is
    // read. The state stays alive for the whole function.
    unsafe {
        let provider = WTHelperProvDataFromStateData(state);
        if provider.is_null() {
            return (0, None);
        }
        let signer = WTHelperGetProvSignerFromChain(provider, 0, false, 0);
        if signer.is_null() {
            return (0, None);
        }
        let chain = (*signer).pChainContext;
        let chain_errors = if chain.is_null() {
            0
        } else {
            (*chain).TrustStatus.dwErrorStatus
        };
        let leaf = WTHelperGetProvCertFromChain(signer, 0);
        if leaf.is_null() || (*leaf).pCert.is_null() || (*(*leaf).pCert).pCertInfo.is_null() {
            return (chain_errors, None);
        }
        let key = (*(*(*leaf).pCert).pCertInfo).SubjectPublicKeyInfo.PublicKey;
        if key.pbData.is_null() || key.cbData == 0 {
            return (chain_errors, None);
        }
        let bytes = std::slice::from_raw_parts(key.pbData, key.cbData as usize);
        (chain_errors, sha256(bytes).map(KeyPin))
    }
}

fn sha256(bytes: &[u8]) -> Option<[u8; 32]> {
    let mut digest = [0_u8; 32];
    // SAFETY: BCRYPT_SHA256_ALG_HANDLE is a pseudo-handle (Windows 10+)
    // that needs no opening or closing; both slices are valid for the call.
    let status = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, bytes, &mut digest) };
    status.is_ok().then_some(digest)
}

fn size_u32<T>() -> u32 {
    u32::try_from(size_of::<T>()).unwrap_or(u32::MAX)
}
