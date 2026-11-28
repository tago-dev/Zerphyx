//! The protocol between `zerphyxd` (LocalSystem) and its clients (UI, CLI).
//!
//! The pipe is the privilege boundary (ARCHITECTURE.md, "Security"), so
//! everything that crosses it is decoded strictly here, before a use case
//! sees it:
//!
//! * [`envelope`] -- framing: a fixed 12-byte header whose length is checked
//!   against [`MAX_PAYLOAD`] before anything is allocated.
//! * [`protocol`] -- the message set as Rust enums. Unknown variants and
//!   unknown fields are errors, never ignored.
//!
//! Encoding is confined to this crate: swapping JSON for something else
//! touches [`envelope`] and nothing outside it.

#![forbid(unsafe_code)]

pub mod envelope;
pub mod protocol;

pub use envelope::{DecodeError, EncodeError, Frame, HEADER_LEN, Header, MessageType};
pub use protocol::{
    Event, Message, ProfileList, RejectReason, Request, Response, ResultLine, ServiceState,
    SessionState, SessionSummary, Status, TransactionReport,
};

/// Bumped on any change to the message set or envelope. A mismatch in
/// `Hello` is a hard `Reject`: the client tells the user to update instead of
/// degrading silently.
pub const PROTOCOL_VERSION: u32 = 1;

/// Largest payload either side accepts. The biggest legitimate message is a
/// journal history or a transaction report with every result line, a few
/// KiB; this leaves room without letting a peer make the service allocate
/// whatever a length field says.
pub const MAX_PAYLOAD: u32 = 256 * 1024;
