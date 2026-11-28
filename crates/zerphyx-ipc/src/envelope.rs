//! Framing: `u32 length | u16 type | u16 flags | u32 correlation_id`, all
//! little-endian, followed by `length` bytes of JSON.
//!
//! A reader takes [`HEADER_LEN`] bytes, calls [`Header::parse`] -- which
//! refuses a length above [`MAX_PAYLOAD`] before the caller allocates
//! anything -- then reads exactly `length` more bytes and calls
//! [`Frame::decode`].
//!
//! Correlation: a request carries a non-zero id chosen by the client, the
//! response repeats it, and events carry 0. Enforced on both encode and
//! decode, so a frame that breaks it is malformed, not merely unusual.

use std::fmt;

use crate::MAX_PAYLOAD;
use crate::protocol::{Event, Message, Request, Response};

/// Bytes before the payload.
pub const HEADER_LEN: usize = 12;

/// The envelope's `type` field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u16)]
pub enum MessageType {
    Request = 1,
    Response = 2,
    Event = 3,
}

impl MessageType {
    const fn from_wire(value: u16) -> Option<Self> {
        match value {
            1 => Some(Self::Request),
            2 => Some(Self::Response),
            3 => Some(Self::Event),
            _ => None,
        }
    }

    const fn of(message: &Message) -> Self {
        match message {
            Message::Request(_) => Self::Request,
            Message::Response(_) => Self::Response,
            Message::Event(_) => Self::Event,
        }
    }

    /// Events are unsolicited and carry 0; everything else is correlated.
    const fn correlation_is_valid(self, id: u32) -> bool {
        match self {
            Self::Event => id == 0,
            Self::Request | Self::Response => id != 0,
        }
    }
}

/// A validated header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Header {
    /// Payload bytes that follow; at most [`MAX_PAYLOAD`].
    pub length: u32,
    pub kind: MessageType,
    pub correlation_id: u32,
}

impl Header {
    /// Validates everything the header alone can tell, so a hostile length
    /// or type is refused before the payload is read.
    pub fn parse(bytes: &[u8; HEADER_LEN]) -> Result<Self, DecodeError> {
        let [l0, l1, l2, l3, t0, t1, f0, f1, c0, c1, c2, c3] = *bytes;
        let length = u32::from_le_bytes([l0, l1, l2, l3]);
        let kind = u16::from_le_bytes([t0, t1]);
        let flags = u16::from_le_bytes([f0, f1]);
        let correlation_id = u32::from_le_bytes([c0, c1, c2, c3]);

        if length > MAX_PAYLOAD {
            return Err(DecodeError::TooLarge(length));
        }
        let kind = MessageType::from_wire(kind).ok_or(DecodeError::UnknownType(kind))?;
        // Reserved. Accepting a set bit would let a future meaning be
        // silently ignored by an old peer.
        if flags != 0 {
            return Err(DecodeError::ReservedFlags(flags));
        }
        if !kind.correlation_is_valid(correlation_id) {
            return Err(DecodeError::BadCorrelation(kind, correlation_id));
        }
        Ok(Self {
            length,
            kind,
            correlation_id,
        })
    }

    #[must_use]
    pub fn to_bytes(self) -> [u8; HEADER_LEN] {
        let mut bytes = [0_u8; HEADER_LEN];
        let parts = [
            &self.length.to_le_bytes()[..],
            &(self.kind as u16).to_le_bytes()[..],
            &0_u16.to_le_bytes()[..],
            &self.correlation_id.to_le_bytes()[..],
        ];
        for (slot, byte) in bytes.iter_mut().zip(parts.concat()) {
            *slot = byte;
        }
        bytes
    }
}

/// A message with its correlation id: what goes over the pipe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub correlation_id: u32,
    pub message: Message,
}

impl Frame {
    #[must_use]
    pub const fn request(correlation_id: u32, request: Request) -> Self {
        Self {
            correlation_id,
            message: Message::Request(request),
        }
    }

    #[must_use]
    pub const fn response(correlation_id: u32, response: Response) -> Self {
        Self {
            correlation_id,
            message: Message::Response(response),
        }
    }

    #[must_use]
    pub const fn event(event: Event) -> Self {
        Self {
            correlation_id: 0,
            message: Message::Event(event),
        }
    }

    /// Header and payload, ready to write.
    pub fn encode(&self) -> Result<Vec<u8>, EncodeError> {
        let kind = MessageType::of(&self.message);
        if !kind.correlation_is_valid(self.correlation_id) {
            return Err(EncodeError::BadCorrelation(kind, self.correlation_id));
        }
        let payload = match &self.message {
            Message::Request(request) => serde_json::to_vec(request),
            Message::Response(response) => serde_json::to_vec(response),
            Message::Event(event) => serde_json::to_vec(event),
        }
        .map_err(|error| EncodeError::Serialize(error.to_string()))?;

        let length = u32::try_from(payload.len())
            .ok()
            .filter(|&length| length <= MAX_PAYLOAD)
            .ok_or(EncodeError::TooLarge(payload.len()))?;
        let header = Header {
            length,
            kind,
            correlation_id: self.correlation_id,
        };
        let mut bytes = Vec::with_capacity(HEADER_LEN + payload.len());
        bytes.extend_from_slice(&header.to_bytes());
        bytes.extend_from_slice(&payload);
        Ok(bytes)
    }

    /// Decodes the payload that followed `header`. `payload` must be exactly
    /// `header.length` bytes.
    pub fn decode(header: Header, payload: &[u8]) -> Result<Self, DecodeError> {
        if payload.len() != header.length as usize {
            return Err(DecodeError::LengthMismatch {
                declared: header.length,
                actual: payload.len(),
            });
        }
        let invalid = |error: serde_json::Error| DecodeError::Payload(error.to_string());
        let message = match header.kind {
            MessageType::Request => {
                Message::Request(serde_json::from_slice(payload).map_err(invalid)?)
            }
            MessageType::Response => {
                Message::Response(serde_json::from_slice(payload).map_err(invalid)?)
            }
            MessageType::Event => Message::Event(serde_json::from_slice(payload).map_err(invalid)?),
        };
        Ok(Self {
            correlation_id: header.correlation_id,
            message,
        })
    }

    /// Decodes one whole frame held in memory: a header and exactly its
    /// payload, nothing after.
    pub fn decode_bytes(bytes: &[u8]) -> Result<Self, DecodeError> {
        let (head, payload) = bytes
            .split_first_chunk::<HEADER_LEN>()
            .ok_or(DecodeError::Truncated(bytes.len()))?;
        Self::decode(Header::parse(head)?, payload)
    }
}

/// Why a frame was refused. The connection that sent it is closed: after a
/// framing error the stream cannot be resynchronized.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecodeError {
    /// Fewer bytes than a header.
    Truncated(usize),
    TooLarge(u32),
    UnknownType(u16),
    ReservedFlags(u16),
    BadCorrelation(MessageType, u32),
    LengthMismatch {
        declared: u32,
        actual: usize,
    },
    /// Not valid JSON for the declared type: malformed, an unknown variant
    /// or an unknown field.
    Payload(String),
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Truncated(len) => {
                write!(f, "frame truncated: {len} bytes, header needs {HEADER_LEN}")
            }
            Self::TooLarge(len) => write!(
                f,
                "payload of {len} bytes exceeds the {MAX_PAYLOAD}-byte limit"
            ),
            Self::UnknownType(kind) => write!(f, "unknown message type {kind}"),
            Self::ReservedFlags(flags) => write!(f, "reserved flags set: {flags:#06x}"),
            Self::BadCorrelation(kind, id) => write!(f, "{kind:?} with correlation id {id}"),
            Self::LengthMismatch { declared, actual } => {
                write!(f, "header declares {declared} payload bytes, got {actual}")
            }
            Self::Payload(reason) => write!(f, "invalid payload: {reason}"),
        }
    }
}

impl std::error::Error for DecodeError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EncodeError {
    TooLarge(usize),
    BadCorrelation(MessageType, u32),
    Serialize(String),
}

impl fmt::Display for EncodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge(len) => write!(
                f,
                "payload of {len} bytes exceeds the {MAX_PAYLOAD}-byte limit"
            ),
            Self::BadCorrelation(kind, id) => write!(f, "{kind:?} with correlation id {id}"),
            Self::Serialize(reason) => write!(f, "cannot serialize: {reason}"),
        }
    }
}

impl std::error::Error for EncodeError {}
