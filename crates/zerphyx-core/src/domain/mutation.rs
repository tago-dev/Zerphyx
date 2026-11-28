//! The single unit of system change.
//!
//! Every change Zerphyx makes -- power plan, registry, service, priority,
//! timer -- is a [`Mutation`]. There is no other path. Code that mutates the
//! system without producing one cannot be journaled and cannot be rolled back
//! after a crash, so it does not ship. See CONTRIBUTING.md.

use std::fmt;

/// What kind of system state a mutation changes.
///
/// The discriminants are part of the journal format and must never change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u16)]
pub enum MutationKind {
    PowerPlan = 1,
    RegistryValue = 2,
    ServiceStartType = 3,
    ProcessPriority = 4,
    TimerResolution = 5,

    /// Stopping a service and changing its start type are two different
    /// changes with two different pre-states, so they are two mutations.
    ///
    /// Packing both into one (a `{start_type, was_running}` pair) would need
    /// a stringly-typed value, and would hide the fact that changing only the
    /// start type leaves a running service running -- an "optimization" the UI
    /// reports as applied but which does nothing until the next reboot.
    ServiceRunState = 6,
}

impl MutationKind {
    /// Every kind, in discriminant order.
    pub const ALL: [Self; 6] = [
        Self::PowerPlan,
        Self::RegistryValue,
        Self::ServiceStartType,
        Self::ProcessPriority,
        Self::TimerResolution,
        Self::ServiceRunState,
    ];

    /// Wire value used by the journal.
    #[must_use]
    pub const fn as_u16(self) -> u16 {
        self as u16
    }

    /// Decodes a wire value. Unknown values are rejected rather than mapped
    /// to a default, so an old reader refuses a newer journal instead of
    /// silently misreading it.
    #[must_use]
    pub const fn from_u16(raw: u16) -> Option<Self> {
        match raw {
            1 => Some(Self::PowerPlan),
            2 => Some(Self::RegistryValue),
            3 => Some(Self::ServiceStartType),
            4 => Some(Self::ProcessPriority),
            5 => Some(Self::TimerResolution),
            6 => Some(Self::ServiceRunState),
            _ => None,
        }
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PowerPlan => "power_plan",
            Self::RegistryValue => "registry_value",
            Self::ServiceStartType => "service_start_type",
            Self::ProcessPriority => "process_priority",
            Self::TimerResolution => "timer_resolution",
            Self::ServiceRunState => "service_run_state",
        }
    }

    /// True for the two kinds that act on a Windows service.
    #[must_use]
    pub const fn targets_service(self) -> bool {
        matches!(self, Self::ServiceStartType | Self::ServiceRunState)
    }
}

impl fmt::Display for MutationKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A value crossing the port boundary -- never a Win32 type.
///
/// `Absent` means the value did not exist: the registry value was missing,
/// the service had no configured start type. It is distinct from an empty
/// string, and the distinction is what makes rollback *delete* instead of
/// writing a default.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum MutationValue {
    #[default]
    Absent,
    Dword(u32),
    Str(String),
    MultiStr(Vec<String>),
}

impl MutationValue {
    /// Human-readable rendering for logs and the UI.
    #[must_use]
    pub fn describe(&self) -> String {
        match self {
            Self::Absent => "<absent>".to_owned(),
            Self::Dword(value) => value.to_string(),
            Self::Str(value) => value.clone(),
            Self::MultiStr(values) => format!("[{}]", values.join(", ")),
        }
    }
}

impl From<u32> for MutationValue {
    fn from(value: u32) -> Self {
        Self::Dword(value)
    }
}

impl From<&str> for MutationValue {
    fn from(value: &str) -> Self {
        Self::Str(value.to_owned())
    }
}

impl From<String> for MutationValue {
    fn from(value: String) -> Self {
        Self::Str(value)
    }
}

impl From<Vec<String>> for MutationValue {
    fn from(values: Vec<String>) -> Self {
        Self::MultiStr(values)
    }
}

/// Lifecycle of one mutation. Discriminants are part of the journal format.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[repr(u16)]
pub enum MutationStatus {
    /// Intent decided, `before` not yet read.
    #[default]
    Planned = 0,
    /// `before` read from the live system; nothing changed yet.
    Captured = 1,
    /// Written to the system.
    Applied = 2,
    /// Read back and matches `after`.
    Verified = 3,
    /// Rolled back to `before`.
    Reverted = 4,
    /// Apply, verify or revert failed.
    Failed = 5,
}

impl MutationStatus {
    #[must_use]
    pub const fn as_u16(self) -> u16 {
        self as u16
    }

    #[must_use]
    pub const fn from_u16(raw: u16) -> Option<Self> {
        match raw {
            0 => Some(Self::Planned),
            1 => Some(Self::Captured),
            2 => Some(Self::Applied),
            3 => Some(Self::Verified),
            4 => Some(Self::Reverted),
            5 => Some(Self::Failed),
            _ => None,
        }
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Planned => "planned",
            Self::Captured => "captured",
            Self::Applied => "applied",
            Self::Verified => "verified",
            Self::Reverted => "reverted",
            Self::Failed => "failed",
        }
    }
}

impl fmt::Display for MutationStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One system change, with everything needed to undo it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mutation {
    pub kind: MutationKind,

    /// UTF-8. Power plan target, `"HKLM\\...|ValueName"`, service name, or
    /// process identity. The platform layer converts to UTF-16 at the Win32
    /// boundary; the core never sees a wide string.
    pub target: String,

    /// Captured pre-state -- never assumed.
    pub before: MutationValue,

    /// Intended post-state.
    pub after: MutationValue,

    /// Distinguishes "restore to X" from "delete". Reverting a value that did
    /// not exist means removing it, not writing a default -- getting this
    /// wrong leaves debris that looks like a successful rollback.
    pub existed_before: bool,

    pub status: MutationStatus,
}

impl Mutation {
    /// A planned mutation: `before` is empty until `capture()` fills it.
    #[must_use]
    pub fn new(kind: MutationKind, target: impl Into<String>, after: MutationValue) -> Self {
        Self {
            kind,
            target: target.into(),
            before: MutationValue::Absent,
            after,
            existed_before: false,
            status: MutationStatus::Planned,
        }
    }

    /// Recorded as applied, by this process or by the journal.
    #[must_use]
    pub fn is_applied(&self) -> bool {
        matches!(
            self.status,
            MutationStatus::Applied | MutationStatus::Verified
        )
    }

    /// True when this mutation might be live on the machine right now.
    ///
    /// Recovery must use this rather than [`is_applied`](Self::is_applied).
    /// The status mark is written to the journal AFTER the change lands, so
    /// there is always a window where the system has been modified but the
    /// journal still says `Captured`. A crash inside that window is not rare:
    /// it is one boundary out of every four in a plan.
    ///
    /// Being pessimistic is free: `before` has been durable since
    /// `append_all`, so reverting a mutation that never landed writes back the
    /// value that is already there. Being optimistic loses the change forever.
    #[must_use]
    pub fn may_be_live(&self) -> bool {
        !matches!(
            self.status,
            MutationStatus::Planned | MutationStatus::Reverted
        )
    }

    /// True when applying would not change anything. The policy engine still
    /// emits these so the journal records that the state was inspected.
    #[must_use]
    pub fn is_noop(&self) -> bool {
        self.status != MutationStatus::Planned && self.existed_before && self.before == self.after
    }
}
