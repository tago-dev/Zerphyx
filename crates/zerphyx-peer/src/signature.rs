//! The service's check that a pipe client is a Zerphyx program
//! (ARCHITECTURE.md, "Security", level 2).
//!
//! A client passes when its image carries an intact Authenticode signature
//! made with a key the service trusts. Trust is pinned to the signer's
//! public key, not to a certificate authority:
//!
//! * a key Tago generates and keeps on the build machine signs builds
//!   today, with no paid certificate: its certificate is self-signed, so
//!   Windows reports the chain as ending in an untrusted root. That one
//!   error is accepted, and only for a pinned key;
//! * a certificate from a public CA, once bought, is pinned the same way,
//!   by its key. A CA-trusted signature from any other key is refused: being
//!   signed by *someone* does not make a program Zerphyx.
//!
//! Every other failure -- no signature, a digest that does not match the
//! file, an expired or malformed certificate -- is refused whatever the key.
//!
//! Nothing is installed in the machine's certificate stores, so a pinned
//! self-signed key gives no program any trust outside this check.
//!
//! What this does not stop: a process running as the same user can inject
//! code into a signed Zerphyx client it started. Level 3 (an interactive
//! session for every change) and the policy's safety rules are what bound
//! such a caller.
//!
//! The judgement ([`judge_signature`]) and the pin format are portable and
//! tested on every OS; reading a signature needs Windows.

use std::fmt;
use std::str::FromStr;

/// `TRUST_E_NOSIGNATURE`: the file carries no embedded signature.
pub const TRUST_E_NOSIGNATURE: u32 = 0x800B_0100;
/// `CERT_E_UNTRUSTEDROOT`: the chain ends in a root Windows does not trust,
/// as a self-signed certificate does.
pub const CERT_E_UNTRUSTEDROOT: u32 = 0x800B_0109;
/// `CERT_TRUST_IS_UNTRUSTED_ROOT`, in a chain's `dwErrorStatus`.
pub const CERT_TRUST_IS_UNTRUSTED_ROOT: u32 = 0x0000_0020;

/// The signers built into this binary: `trusted-signers.txt` beside this
/// crate's `Cargo.toml`, one [`KeyPin`] per line.
const BUILT_IN: &str = include_str!("../trusted-signers.txt");

/// The SHA-256 of a signer certificate's public key: the bytes of its
/// `subjectPublicKey` BIT STRING, which is what PowerShell's
/// `$certificate.GetPublicKey()` returns. A key pin survives re-issuing the
/// certificate for the same key, and a renewal with a new key needs a new
/// pin, so nothing is trusted that was not pinned on purpose.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct KeyPin(pub [u8; 32]);

impl fmt::Debug for KeyPin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "KeyPin({self})")
    }
}

impl fmt::Display for KeyPin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in self.0 {
            write!(f, "{byte:02x}")?;
        }
        Ok(())
    }
}

impl FromStr for KeyPin {
    type Err = String;

    /// 64 hex digits, either case; `:` and spaces between them are ignored,
    /// so a fingerprint can be pasted as Windows or OpenSSL prints it.
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let digits: Vec<u8> = text
            .bytes()
            .filter(|byte| !matches!(byte, b':' | b' '))
            .collect();
        if digits.len() != 64 || !digits.iter().all(u8::is_ascii_hexdigit) {
            return Err(format!("{text:?} is not a SHA-256 key pin (64 hex digits)"));
        }
        let mut pin = [0_u8; 32];
        let (pairs, _) = digits.as_chunks::<2>();
        for (slot, pair) in pin.iter_mut().zip(pairs) {
            let pair = std::str::from_utf8(pair).map_err(|_| format!("{text:?} is not hex"))?;
            *slot = u8::from_str_radix(pair, 16).map_err(|_| format!("{text:?} is not hex"))?;
        }
        Ok(Self(pin))
    }
}

/// Reads a signer list: one pin per line; blank lines and everything after
/// a `#` are ignored.
pub fn parse_signers(text: &str) -> Result<Vec<KeyPin>, String> {
    text.lines()
        .enumerate()
        .filter_map(|(index, line)| {
            let line = line.split('#').next().unwrap_or_default().trim();
            (!line.is_empty()).then(|| {
                line.parse()
                    .map_err(|error| format!("line {}: {error}", index + 1))
            })
        })
        .collect()
}

/// The signers this binary was built to trust.
pub fn built_in_signers() -> Result<Vec<KeyPin>, String> {
    parse_signers(BUILT_IN).map_err(|error| format!("trusted-signers.txt, {error}"))
}

/// What Windows reported about one file's signature.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignatureReport {
    /// `WinVerifyTrust`'s result, as an unsigned HRESULT; 0 is success.
    pub trust: u32,
    /// The primary signer's chain: `CERT_TRUST_STATUS.dwErrorStatus`; 0
    /// when there is no chain.
    pub chain_errors: u32,
    /// The primary signer's key; `None` when no signer could be read.
    pub signer: Option<KeyPin>,
}

/// Why a client is not trusted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignatureRefusal {
    /// The image carries no signature.
    Unsigned,
    /// Signed, but the signature does not hold: Windows' result says why.
    Invalid { trust: u32, chain_errors: u32 },
    /// A valid signature, by a key this service does not trust.
    UnknownSigner { signer: KeyPin },
    /// The image or its signature could not be read.
    Query(String),
}

impl fmt::Display for SignatureRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsigned => f.write_str("the client is not signed"),
            Self::Invalid {
                trust,
                chain_errors,
            } => write!(
                f,
                "the client's signature is not valid (0x{trust:08X}, chain status 0x{chain_errors:08X})"
            ),
            Self::UnknownSigner { signer } => {
                write!(
                    f,
                    "the client is signed by a key this service does not trust ({signer})"
                )
            }
            Self::Query(what) => f.write_str(what),
        }
    }
}

impl std::error::Error for SignatureRefusal {}

/// Whether `report` shows a signature by one of `trusted`.
///
/// * Success from Windows: the key must still be pinned.
/// * `CERT_E_UNTRUSTEDROOT`, with the chain reporting nothing but an
///   untrusted root: a self-signed signer, accepted only if pinned.
///   Windows checks the file's digest and the signature itself before it
///   judges the chain, so a tampered file reports `TRUST_E_BAD_DIGEST`
///   instead and is refused below.
/// * Anything else is refused.
pub fn judge_signature(
    report: &SignatureReport,
    trusted: &[KeyPin],
) -> Result<(), SignatureRefusal> {
    let invalid = SignatureRefusal::Invalid {
        trust: report.trust,
        chain_errors: report.chain_errors,
    };
    let acceptable = match report.trust {
        0 => true,
        CERT_E_UNTRUSTEDROOT => report.chain_errors == CERT_TRUST_IS_UNTRUSTED_ROOT,
        TRUST_E_NOSIGNATURE => return Err(SignatureRefusal::Unsigned),
        _ => false,
    };
    if !acceptable {
        return Err(invalid);
    }
    let Some(signer) = report.signer else {
        return Err(invalid);
    };
    if trusted.contains(&signer) {
        Ok(())
    } else {
        Err(SignatureRefusal::UnknownSigner { signer })
    }
}
