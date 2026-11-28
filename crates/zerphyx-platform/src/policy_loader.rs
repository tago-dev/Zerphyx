//! Loads the canonical policy table from `policy/policy.toml`.
//!
//! The only place in v2 that reads the policy from disk: the core receives a
//! finished [`PolicyTable`] and never touches a file. Port of v1's
//! `infrastructure/logging_and_config/policy_loader.py`.
//!
//! Fails closed. Without a valid policy there is no safe optimization, so a
//! missing, malformed or ambiguous policy is an error, never a silent
//! default. Beyond v1's checks, this loader also refuses:
//!
//! * unknown fields -- a typo such as `per_adaptor = true` would otherwise be
//!   ignored and the tweak written to a literal `{adapter_guid}` key;
//! * a `value` that does not match its `value_type`, or a DWORD outside
//!   `u32` -- v1 passed whatever TOML held straight to `winreg`;
//! * `per_adapter` disagreeing with the placeholder in `sub_key`;
//! * an unknown hive, a malformed power-scheme GUID, a service listed as both
//!   critical and tunable, and empty names.
//!
//! This module needs no Win32, so unlike the rest of the crate it builds on
//! every OS; the Linux CI job checks the real `policy.toml` through it.

use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::path::Path;

use serde::Deserialize;
use zerphyx_core::{Effect, PolicyTable, Provenance, RegistryTweak, RegistryValueType, TweakValue};

/// The `schema_version` this loader understands.
pub const SUPPORTED_SCHEMA: i64 = 1;

const ADAPTER_GUID_PLACEHOLDER: &str = zerphyx_core::domain::policy_table::ADAPTER_GUID_PLACEHOLDER;

/// The hives a tweak may name; the registry adapter accepts exactly these.
const HIVES: [&str; 2] = ["HKEY_LOCAL_MACHINE", "HKEY_CURRENT_USER"];

/// The policy is missing, malformed or of an unsupported version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolicyError(String);

impl PolicyError {
    fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }

    #[must_use]
    pub fn message(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for PolicyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid policy: {}", self.0)
    }
}

impl std::error::Error for PolicyError {}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPolicy {
    schema_version: Option<i64>,
    power: Option<RawPower>,
    #[serde(default)]
    services: RawServices,
    #[serde(default)]
    registry_tweaks: Vec<RawTweak>,
    #[serde(default)]
    games: BTreeMap<String, String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPower {
    high_performance_guid: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawServices {
    #[serde(default)]
    critical: Vec<String>,
    #[serde(default)]
    competitive_tunable: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawTweak {
    hive: String,
    sub_key: String,
    value_name: String,
    value: RawValue,
    value_type: String,
    provenance: String,
    effect: Option<String>,
    #[serde(default)]
    doc: String,
    #[serde(default)]
    note: String,
    #[serde(default)]
    per_adapter: bool,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum RawValue {
    Integer(i64),
    Text(String),
}

/// Reads and validates the policy file at `path`.
pub fn load_policy(path: &Path) -> Result<PolicyTable, PolicyError> {
    let text = std::fs::read_to_string(path)
        .map_err(|error| PolicyError::new(format!("cannot read {}: {error}", path.display())))?;
    parse_policy(&text)
}

/// Parses and validates policy text.
pub fn parse_policy(text: &str) -> Result<PolicyTable, PolicyError> {
    let raw: RawPolicy = toml::from_str(text)
        .map_err(|error| PolicyError::new(format!("malformed TOML: {error}")))?;

    match raw.schema_version {
        Some(SUPPORTED_SCHEMA) => {}
        Some(other) => {
            return Err(PolicyError::new(format!(
                "schema_version {other} is not supported (expected {SUPPORTED_SCHEMA})"
            )));
        }
        None => return Err(PolicyError::new("schema_version is missing")),
    }

    let power = raw
        .power
        .ok_or_else(|| PolicyError::new("[power].high_performance_guid is missing"))?;
    if !is_plain_guid(&power.high_performance_guid) {
        return Err(PolicyError::new(format!(
            "[power].high_performance_guid {:?} is not a GUID",
            power.high_performance_guid
        )));
    }

    check_services(&raw.services)?;

    let tweaks = raw
        .registry_tweaks
        .into_iter()
        .enumerate()
        .map(|(index, tweak)| parse_tweak(tweak, index))
        .collect::<Result<Vec<_>, _>>()?;

    for (name, executable) in &raw.games {
        if name.trim().is_empty() || executable.trim().is_empty() {
            return Err(PolicyError::new(format!(
                "[games] has an empty entry: {name:?} = {executable:?}"
            )));
        }
    }

    Ok(PolicyTable::new(
        power.high_performance_guid,
        raw.services.critical,
        raw.services.competitive_tunable,
        tweaks,
        raw.games,
    ))
}

fn check_services(services: &RawServices) -> Result<(), PolicyError> {
    let all = services
        .critical
        .iter()
        .chain(&services.competitive_tunable);
    if let Some(empty) = all.clone().find(|name| name.trim().is_empty()) {
        return Err(PolicyError::new(format!(
            "[services] has an empty service name {empty:?}"
        )));
    }

    // The safety validator lets "critical" win, so this would not be unsafe;
    // it is refused because it means the policy contradicts itself.
    let critical: HashSet<String> = services
        .critical
        .iter()
        .map(|s| s.to_ascii_lowercase())
        .collect();
    if let Some(both) = services
        .competitive_tunable
        .iter()
        .find(|s| critical.contains(&s.to_ascii_lowercase()))
    {
        return Err(PolicyError::new(format!(
            "service {both:?} is listed as both critical and competitive_tunable"
        )));
    }
    Ok(())
}

fn parse_tweak(raw: RawTweak, index: usize) -> Result<RegistryTweak, PolicyError> {
    let at = |problem: String| {
        PolicyError::new(format!(
            "registry_tweaks[{index}] ({}): {problem}",
            raw.value_name
        ))
    };

    if !HIVES.contains(&raw.hive.as_str()) {
        return Err(at(format!("unknown hive {:?}", raw.hive)));
    }
    if raw.sub_key.is_empty() || raw.value_name.is_empty() {
        return Err(at("sub_key and value_name must not be empty".to_owned()));
    }
    if raw.value_name.contains('|') || raw.sub_key.contains('|') {
        return Err(at(
            "'|' separates key from value in a target and cannot appear in either".to_owned(),
        ));
    }

    let has_placeholder = raw.sub_key.contains(ADAPTER_GUID_PLACEHOLDER);
    if raw.per_adapter != has_placeholder {
        return Err(at(format!(
            "per_adapter = {} but sub_key {} the {ADAPTER_GUID_PLACEHOLDER} placeholder",
            raw.per_adapter,
            if has_placeholder { "contains" } else { "lacks" }
        )));
    }

    let (value_type, value) = match (raw.value_type.as_str(), &raw.value) {
        ("REG_DWORD", RawValue::Integer(number)) => {
            let dword = u32::try_from(*number)
                .map_err(|_| at(format!("value {number} does not fit a REG_DWORD")))?;
            (RegistryValueType::Dword, TweakValue::Dword(dword))
        }
        ("REG_SZ", RawValue::Text(text)) => (RegistryValueType::Sz, TweakValue::Str(text.clone())),
        ("REG_DWORD" | "REG_SZ", value) => {
            return Err(at(format!(
                "value {value:?} does not match value_type {}",
                raw.value_type
            )));
        }
        (other, _) => return Err(at(format!("unsupported value_type {other:?}"))),
    };

    let provenance = match raw.provenance.as_str() {
        "documented" => Provenance::Documented,
        "legacy-documented" => Provenance::LegacyDocumented,
        "undocumented" => Provenance::Undocumented,
        other => return Err(at(format!("invalid provenance {other:?}"))),
    };

    let effect = match raw.effect.as_deref() {
        None | Some("active") => Effect::Active,
        Some("no-op") => Effect::NoOp,
        Some("requires-reboot") => Effect::RequiresReboot,
        Some(other) => return Err(at(format!("invalid effect {other:?}"))),
    };

    Ok(RegistryTweak {
        hive: raw.hive,
        sub_key: raw.sub_key,
        value_name: raw.value_name,
        value,
        value_type,
        provenance,
        effect,
        doc: raw.doc,
        note: raw.note.trim().to_owned(),
        per_adapter: raw.per_adapter,
    })
}

/// `8-4-4-4-12` hex digits, no braces -- the form the power adapter takes.
fn is_plain_guid(text: &str) -> bool {
    let lengths = [8, 4, 4, 4, 12];
    let groups: Vec<&str> = text.split('-').collect();
    groups.len() == lengths.len()
        && groups
            .iter()
            .zip(lengths)
            .all(|(group, len)| group.len() == len && group.bytes().all(|b| b.is_ascii_hexdigit()))
}
