//! The client signature judgement, on reports as Windows would give them,
//! and the signer list format. Portable.

use zerphyx_peer::signature::{
    CERT_E_UNTRUSTEDROOT, CERT_TRUST_IS_UNTRUSTED_ROOT, KeyPin, SignatureRefusal, SignatureReport,
    TRUST_E_NOSIGNATURE, built_in_signers, judge_signature, parse_signers,
};

const PINNED: KeyPin = KeyPin([0xAB; 32]);
const OTHER: KeyPin = KeyPin([0x01; 32]);
/// `TRUST_E_BAD_DIGEST`: the file changed after it was signed.
const TRUST_E_BAD_DIGEST: u32 = 0x8009_6010;
/// `CERT_E_EXPIRED`.
const CERT_E_EXPIRED: u32 = 0x800B_0101;
/// `CERT_TRUST_IS_NOT_TIME_VALID`, in a chain's error status.
const CERT_TRUST_IS_NOT_TIME_VALID: u32 = 0x0000_0001;

fn report(trust: u32, chain_errors: u32, signer: Option<KeyPin>) -> SignatureReport {
    SignatureReport {
        trust,
        chain_errors,
        signer,
    }
}

#[test]
fn a_self_signed_pinned_key_is_trusted() {
    let self_signed = report(
        CERT_E_UNTRUSTEDROOT,
        CERT_TRUST_IS_UNTRUSTED_ROOT,
        Some(PINNED),
    );
    assert_eq!(judge_signature(&self_signed, &[OTHER, PINNED]), Ok(()));
}

#[test]
fn a_ca_trusted_pinned_key_is_trusted() {
    assert_eq!(
        judge_signature(&report(0, 0, Some(PINNED)), &[PINNED]),
        Ok(())
    );
}

#[test]
fn a_ca_trusted_key_that_is_not_pinned_is_refused() {
    assert_eq!(
        judge_signature(&report(0, 0, Some(OTHER)), &[PINNED]),
        Err(SignatureRefusal::UnknownSigner { signer: OTHER })
    );
}

#[test]
fn a_self_signed_key_that_is_not_pinned_is_refused() {
    let self_signed = report(
        CERT_E_UNTRUSTEDROOT,
        CERT_TRUST_IS_UNTRUSTED_ROOT,
        Some(OTHER),
    );
    assert_eq!(
        judge_signature(&self_signed, &[PINNED]),
        Err(SignatureRefusal::UnknownSigner { signer: OTHER })
    );
}

#[test]
fn an_unsigned_image_is_refused() {
    assert_eq!(
        judge_signature(&report(TRUST_E_NOSIGNATURE, 0, None), &[PINNED]),
        Err(SignatureRefusal::Unsigned)
    );
}

#[test]
fn a_tampered_image_is_refused_even_with_a_pinned_key() {
    assert_eq!(
        judge_signature(&report(TRUST_E_BAD_DIGEST, 0, Some(PINNED)), &[PINNED]),
        Err(SignatureRefusal::Invalid {
            trust: TRUST_E_BAD_DIGEST,
            chain_errors: 0
        })
    );
}

#[test]
fn an_untrusted_root_with_another_chain_error_is_refused() {
    let errors = CERT_TRUST_IS_UNTRUSTED_ROOT | CERT_TRUST_IS_NOT_TIME_VALID;
    assert!(matches!(
        judge_signature(
            &report(CERT_E_UNTRUSTEDROOT, errors, Some(PINNED)),
            &[PINNED]
        ),
        Err(SignatureRefusal::Invalid { .. })
    ));
}

#[test]
fn an_expired_pinned_key_is_refused() {
    assert!(matches!(
        judge_signature(
            &report(CERT_E_EXPIRED, CERT_TRUST_IS_NOT_TIME_VALID, Some(PINNED)),
            &[PINNED]
        ),
        Err(SignatureRefusal::Invalid { .. })
    ));
}

#[test]
fn a_success_without_a_readable_signer_is_refused() {
    assert!(matches!(
        judge_signature(&report(0, 0, None), &[PINNED]),
        Err(SignatureRefusal::Invalid { .. })
    ));
}

#[test]
fn no_pins_trust_no_one() {
    assert_eq!(
        judge_signature(&report(0, 0, Some(PINNED)), &[]),
        Err(SignatureRefusal::UnknownSigner { signer: PINNED })
    );
}

#[test]
fn a_pin_round_trips_through_hex() {
    let text = "ab".repeat(32);
    let pin: KeyPin = text.parse().unwrap_or_else(|error| unreachable!("{error}"));
    assert_eq!(pin, PINNED);
    assert_eq!(pin.to_string(), text);
}

#[test]
fn a_pin_may_be_upper_case_and_separated() {
    let text = ["AB"; 32].join(":");
    assert_eq!(text.parse::<KeyPin>(), Ok(PINNED));
    assert_eq!(["ab"; 32].join(" ").parse::<KeyPin>(), Ok(PINNED));
}

#[test]
fn a_malformed_pin_is_rejected() {
    for text in [
        "",
        "ab",
        &"ab".repeat(31),
        &"ab".repeat(33),
        &format!("{}zz", "ab".repeat(31)),
        &format!("+a{}", "ab".repeat(31)),
    ] {
        assert!(text.parse::<KeyPin>().is_err(), "{text:?} was accepted");
    }
}

#[test]
fn a_signer_list_skips_comments_and_blank_lines() {
    let list = format!(
        "# Zerphyx signers\n\n{}  # Tago's build machine\n   \n{}\n",
        "ab".repeat(32),
        "01".repeat(32)
    );
    assert_eq!(parse_signers(&list), Ok(vec![PINNED, OTHER]));
}

#[test]
fn a_bad_line_in_a_signer_list_is_reported_by_number() {
    let list = format!("{}\nnot a pin\n", "ab".repeat(32));
    let error = parse_signers(&list).unwrap_err();
    assert!(error.starts_with("line 2:"), "{error}");
}

#[test]
fn the_built_in_list_parses() {
    assert!(built_in_signers().is_ok());
}
