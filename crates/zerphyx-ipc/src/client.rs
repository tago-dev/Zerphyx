//! The client side: handshake, then one request at a time.
//!
//! Built on `std` alone, with no `unsafe`, so the UI and CLI reach the
//! service without depending on anything that can touch the machine.
//!
//! Sequential by design: `call` writes a request and reads until its
//! response, setting aside any events that arrive in between. That is all
//! the CLI needs. A UI that must react to events while idle will need a
//! reader running on its own (R4, `service_client.rs`).

use std::collections::VecDeque;
use std::fmt;
use std::io::{Read, Write};

use crate::PROTOCOL_VERSION;
use crate::envelope::Frame;
use crate::protocol::{Event, Message, RejectReason, Request, Response};
use crate::stream::{ReadError, WriteError, read_frame, write_frame};

/// The pipe `zerphyxd` listens on.
pub const PIPE_NAME: &str = r"\\.\pipe\zerphyx";

/// The access a client asks for when it opens the pipe: exactly what the
/// service DACL grants interactive users. Kept equal to
/// `zerphyx_platform::pipe_server::CLIENT_ACCESS` by a test there.
pub const CLIENT_ACCESS: u32 = 0x0012_018B;

#[derive(Debug)]
pub enum ClientError {
    Read(ReadError),
    Write(WriteError),
    /// The service refused the request.
    Rejected {
        reason: RejectReason,
        detail: String,
    },
    /// The service broke the protocol: a request sent to the client, or a
    /// response to a request that was never made.
    Protocol(String),
    /// Connecting failed (Windows only).
    Connect(std::io::Error),
}

impl fmt::Display for ClientError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Read(error) => error.fmt(f),
            Self::Write(error) => error.fmt(f),
            Self::Rejected { reason, detail } => write!(f, "rejected ({reason:?}): {detail}"),
            Self::Protocol(what) => write!(f, "protocol violation: {what}"),
            Self::Connect(error) => write!(f, "cannot connect to the service: {error}"),
        }
    }
}

impl std::error::Error for ClientError {}

/// A connection that has completed `Hello`.
#[derive(Debug)]
pub struct Client<S> {
    stream: S,
    last_id: u32,
    events: VecDeque<Event>,
}

impl<S: Read + Write> Client<S> {
    /// Sends `Hello` with this build's [`PROTOCOL_VERSION`]. Anything but
    /// `Ack` ends the connection: a version mismatch is reported, never
    /// worked around.
    pub fn handshake(stream: S) -> Result<Self, ClientError> {
        let mut client = Self {
            stream,
            last_id: 0,
            events: VecDeque::new(),
        };
        match client.call(Request::Hello {
            protocol_version: PROTOCOL_VERSION,
        })? {
            Response::Ack => Ok(client),
            other => Err(ClientError::Protocol(format!(
                "Hello answered with {other:?}"
            ))),
        }
    }

    /// Sends `request` and returns its response. `Reject` comes back as
    /// [`ClientError::Rejected`]; events that arrive first are kept for
    /// [`take_events`](Self::take_events).
    pub fn call(&mut self, request: Request) -> Result<Response, ClientError> {
        // Wrapping skips 0, which only events may carry.
        self.last_id = self.last_id.checked_add(1).unwrap_or(1);
        let id = self.last_id;
        write_frame(&mut self.stream, &Frame::request(id, request)).map_err(ClientError::Write)?;

        loop {
            let frame = read_frame(&mut self.stream).map_err(ClientError::Read)?;
            match frame.message {
                Message::Event(event) => self.events.push_back(event),
                Message::Response(_) if frame.correlation_id != id => {
                    return Err(ClientError::Protocol(format!(
                        "response to request {} while waiting for {id}",
                        frame.correlation_id
                    )));
                }
                Message::Response(Response::Reject { reason, detail }) => {
                    return Err(ClientError::Rejected { reason, detail });
                }
                Message::Response(response) => return Ok(response),
                Message::Request(request) => {
                    return Err(ClientError::Protocol(format!(
                        "the service sent a request: {request:?}"
                    )));
                }
            }
        }
    }

    /// Events received so far, oldest first.
    pub fn take_events(&mut self) -> Vec<Event> {
        self.events.drain(..).collect()
    }
}

/// Opens `pipe_name` and completes the handshake.
///
/// Sends `Hello` to whoever holds the name. A client that must know it is
/// talking to the service first calls [`open`], checks the server end of
/// the handle (`zerphyx-peer`), and only then calls [`Client::handshake`].
#[cfg(windows)]
pub fn connect(
    pipe_name: &str,
    timeout: std::time::Duration,
) -> Result<Client<std::fs::File>, ClientError> {
    Client::handshake(open(pipe_name, timeout)?)
}

/// Opens `pipe_name` without sending anything, waiting up to `timeout`
/// while every instance is busy.
///
/// Asks for exactly the access the service's DACL grants (read, write
/// data, write attributes); `GENERIC_WRITE` would be refused, since it
/// includes creating pipe instances. Identification-level impersonation
/// only: whoever holds the pipe may learn who connected, but never act as
/// the user.
#[cfg(windows)]
pub fn open(pipe_name: &str, timeout: std::time::Duration) -> Result<std::fs::File, ClientError> {
    use std::os::windows::fs::OpenOptionsExt;
    use std::time::Instant;

    const SECURITY_IDENTIFICATION: u32 = 0x0001_0000;
    const ERROR_PIPE_BUSY: i32 = 231;

    let deadline = Instant::now() + timeout;
    loop {
        let opened = std::fs::OpenOptions::new()
            .access_mode(CLIENT_ACCESS)
            .security_qos_flags(SECURITY_IDENTIFICATION)
            .open(pipe_name);
        match opened {
            Ok(file) => return Ok(file),
            // Every instance is serving someone; one frees up shortly.
            Err(error)
                if error.raw_os_error() == Some(ERROR_PIPE_BUSY) && Instant::now() < deadline =>
            {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            Err(error) => return Err(ClientError::Connect(error)),
        }
    }
}
