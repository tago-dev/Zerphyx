//! `WinVerifyTrust` on real files: copies of this test executable, signed
//! with a throwaway key by the repository's own scripts
//! (`tools/signing`). Creates a certificate in the current user's store and
//! deletes it, so it is behind `--features platform-tests`; CI runs it on
//! its disposable runner.

#![cfg(all(windows, feature = "platform-tests"))]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::{Path, PathBuf};
use std::process::Command;

use zerphyx_peer::signature::{CERT_E_UNTRUSTEDROOT, KeyPin, SignatureRefusal};
use zerphyx_peer::{signature_of_file, verify_file};

fn script(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tools/signing")
        .join(name)
}

/// Windows PowerShell 5.1. `PSModulePath` is not passed on: when the test
/// runs under PowerShell 7 (as on the CI runner), the inherited path points
/// 5.1 at 7's modules, `Microsoft.PowerShell.Security` fails to load, and
/// the `Cert:` drive does not exist.
fn windows_powershell() -> Command {
    let mut command = Command::new("powershell.exe");
    command.env_remove("PSModulePath");
    command
}

fn powershell(script: &Path, args: &[&str]) -> String {
    let output = windows_powershell()
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
        ])
        .arg(script)
        .args(args)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(
        output.status.success(),
        "{} failed:\n{stdout}\n{}",
        script.display(),
        String::from_utf8_lossy(&output.stderr)
    );
    stdout
}

/// A throwaway signing key, deleted from the store with its private key
/// on drop.
struct Key {
    thumbprint: String,
    pin: KeyPin,
}

impl Key {
    fn create() -> Self {
        let output = powershell(
            &script("new-signing-key.ps1"),
            &["-Subject", "CN=Zerphyx Test Signer", "-ValidDays", "1"],
        );
        let field = |name: &str| {
            output
                .lines()
                .find_map(|line| line.trim().strip_prefix(name))
                .unwrap_or_else(|| panic!("no {name} in:\n{output}"))
                .to_owned()
        };
        Self {
            thumbprint: field("thumbprint="),
            pin: field("pin=").parse().unwrap(),
        }
    }

    fn sign(&self, files: &[&Path]) {
        let mut args = vec!["-Thumbprint", self.thumbprint.as_str()];
        let paths: Vec<String> = files.iter().map(|f| f.display().to_string()).collect();
        args.extend(paths.iter().map(String::as_str));
        powershell(&script("sign.ps1"), &args);
    }
}

impl Drop for Key {
    fn drop(&mut self) {
        let _ = windows_powershell()
            .args(["-NoProfile", "-NonInteractive", "-Command"])
            .arg(format!(
                r"Remove-Item -LiteralPath 'Cert:\CurrentUser\My\{}' -DeleteKey",
                self.thumbprint
            ))
            .status();
    }
}

struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// One test: the key is created once, and every case is a copy of the same
/// executable, so each differs from the others in one respect only.
#[test]
fn only_an_intact_signature_by_a_pinned_key_is_trusted() {
    let dir = TempDir(std::env::temp_dir().join(format!("zerphyx-signing-{}", std::process::id())));
    std::fs::create_dir_all(&dir.0).unwrap();
    let this = std::env::current_exe().unwrap();
    let copy = |name: &str| {
        let path = dir.0.join(name);
        std::fs::copy(&this, &path).unwrap();
        path
    };
    let unsigned = copy("unsigned.exe");
    let signed = copy("signed.exe");
    let tampered = copy("tampered.exe");

    let key = Key::create();
    key.sign(&[&signed, &tampered]);

    // A byte in the middle of the image -- code or data, not the signature
    // at the end -- changed after signing.
    let mut bytes = std::fs::read(&tampered).unwrap();
    let middle = bytes.len() / 2;
    bytes[middle] ^= 0xFF;
    std::fs::write(&tampered, bytes).unwrap();

    let report = signature_of_file(&signed).unwrap();
    assert_eq!(report.trust, CERT_E_UNTRUSTEDROOT, "{report:?}");
    assert_eq!(
        report.signer,
        Some(key.pin),
        "the script's pin is not the key Windows read"
    );

    assert_eq!(verify_file(&signed, &[key.pin]), Ok(()));
    assert_eq!(
        verify_file(&signed, &[KeyPin([0; 32])]),
        Err(SignatureRefusal::UnknownSigner { signer: key.pin })
    );
    assert!(
        matches!(
            verify_file(&tampered, &[key.pin]),
            Err(SignatureRefusal::Invalid { .. })
        ),
        "{:?}",
        signature_of_file(&tampered)
    );
    assert_eq!(
        verify_file(&unsigned, &[key.pin]),
        Err(SignatureRefusal::Unsigned)
    );
}
