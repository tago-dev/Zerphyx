//! The per-connection gate, before a request reaches the host
//! (ARCHITECTURE.md, "Security", levels 2 and 3).
//!
//! * A client whose signature was refused ([`Authorization::Refused`]) is
//!   answered `NotAuthorized` and disconnected, whatever it sends first.
//! * `Hello` first, with this build's protocol version; anything else
//!   first, or another version, ends the connection.
//! * A mutating request needs a caller in an interactive session.
//!
//! The signature itself is checked when the client connects
//! (`zerphyx_peer::verify_client`, in the pipe loop); this gate acts on
//! the result.

use zerphyx_ipc::{PROTOCOL_VERSION, RejectReason, Request, Response};
use zerphyx_peer::signature::KeyPin;

/// Which clients the service accepts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientTrust {
    /// Those whose image is signed by one of these keys -- the default.
    Signers(Vec<KeyPin>),
    /// Any client, signed or not: `--allow-unsigned-clients`, for
    /// development and tests only. Setting it on an installed service takes
    /// an administrator, as does any change to the service's command line.
    AnyClient,
}

/// The outcome of the client's signature check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Authorization {
    /// Signed by a trusted key.
    Verified,
    /// Not checked: the service accepts any client.
    Unchecked,
    /// Refused; the text says why, and is sent to the client.
    Refused(String),
}

/// Who is on the other end, as the kernel reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Caller {
    pub pid: u32,
    /// The caller's Terminal Services session; `None` if it could not be
    /// read (the process may already have exited).
    pub session_id: Option<u32>,
}

impl Caller {
    /// Session 0 is where services run; nobody logs on there. A caller
    /// whose session cannot be read is not trusted to be interactive.
    #[must_use]
    pub const fn is_interactive(&self) -> bool {
        matches!(self.session_id, Some(session) if session != 0)
    }
}

/// What to do with one incoming request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Admission {
    /// Pass it to the host.
    Forward,
    /// Answer with this and keep the connection.
    Answer(Response),
    /// Answer with this, then close the connection.
    Close(Response),
}

fn reject(reason: RejectReason, detail: impl Into<String>) -> Response {
    Response::Reject {
        reason,
        detail: detail.into(),
    }
}

/// The state of one connection.
#[derive(Debug)]
pub struct Gate {
    authorization: Authorization,
    greeted: bool,
}

impl Gate {
    /// A connection whose client's signature check ended in `authorization`.
    #[must_use]
    pub const fn new(authorization: Authorization) -> Self {
        Self {
            authorization,
            greeted: false,
        }
    }

    #[must_use]
    pub const fn greeted(&self) -> bool {
        self.greeted
    }

    pub fn admit(&mut self, request: &Request, caller: &Caller) -> Admission {
        if let Authorization::Refused(why) = &self.authorization {
            return Admission::Close(reject(RejectReason::NotAuthorized, why.clone()));
        }
        if !self.greeted {
            return match request {
                Request::Hello { protocol_version } if *protocol_version == PROTOCOL_VERSION => {
                    self.greeted = true;
                    Admission::Answer(Response::Ack)
                }
                Request::Hello { protocol_version } => Admission::Close(reject(
                    RejectReason::VersionMismatch,
                    format!(
                        "the client speaks protocol {protocol_version}, this service {PROTOCOL_VERSION}; update Zerphyx"
                    ),
                )),
                _ => Admission::Close(reject(
                    RejectReason::HelloRequired,
                    "the first message must be Hello",
                )),
            };
        }

        if matches!(request, Request::Hello { .. }) {
            return Admission::Answer(reject(
                RejectReason::InvalidRequest,
                "Hello was already exchanged",
            ));
        }
        if request.is_mutating() && !caller.is_interactive() {
            return Admission::Answer(reject(
                RejectReason::NotInteractive,
                "changes can only be requested from an interactive session",
            ));
        }
        Admission::Forward
    }
}
