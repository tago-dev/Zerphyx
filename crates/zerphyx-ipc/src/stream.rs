//! Frames over any byte stream: the pipe in production, a buffer in tests.

use std::fmt;
use std::io::{self, Read, Write};

use crate::envelope::{DecodeError, EncodeError, Frame, HEADER_LEN, Header};

/// Why no frame could be read.
#[derive(Debug)]
pub enum ReadError {
    /// The peer closed the stream cleanly, between frames.
    Closed,
    /// The stream failed, or ended in the middle of a frame.
    Io(io::Error),
    /// The bytes were not a valid frame. The stream cannot be
    /// resynchronized after this; close it.
    Decode(DecodeError),
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Closed => f.write_str("the peer closed the connection"),
            Self::Io(error) => write!(f, "read failed: {error}"),
            Self::Decode(error) => write!(f, "malformed frame: {error}"),
        }
    }
}

impl std::error::Error for ReadError {}

/// Reads exactly one frame. The header is validated -- including the
/// payload length limit -- before the payload buffer is allocated.
pub fn read_frame(mut stream: impl Read) -> Result<Frame, ReadError> {
    let mut head = [0_u8; HEADER_LEN];
    let mut filled = 0;
    while filled < HEADER_LEN {
        let slot = head.get_mut(filled..).unwrap_or_default();
        match stream.read(slot) {
            Ok(0) if filled == 0 => return Err(ReadError::Closed),
            Ok(0) => {
                return Err(ReadError::Io(io::ErrorKind::UnexpectedEof.into()));
            }
            Ok(count) => filled += count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(ReadError::Io(error)),
        }
    }
    let header = Header::parse(&head).map_err(ReadError::Decode)?;
    let mut payload = vec![0_u8; header.length as usize];
    stream.read_exact(&mut payload).map_err(ReadError::Io)?;
    Frame::decode(header, &payload).map_err(ReadError::Decode)
}

/// Why a frame could not be written.
#[derive(Debug)]
pub enum WriteError {
    Encode(EncodeError),
    Io(io::Error),
}

impl fmt::Display for WriteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Encode(error) => write!(f, "cannot encode: {error}"),
            Self::Io(error) => write!(f, "write failed: {error}"),
        }
    }
}

impl std::error::Error for WriteError {}

/// Writes one whole frame in a single `write_all`, so frames written from
/// two threads through a shared lock never interleave mid-frame.
pub fn write_frame(mut stream: impl Write, frame: &Frame) -> Result<(), WriteError> {
    let bytes = frame.encode().map_err(WriteError::Encode)?;
    stream.write_all(&bytes).map_err(WriteError::Io)?;
    stream.flush().map_err(WriteError::Io)
}
