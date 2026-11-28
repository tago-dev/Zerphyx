//! Frame I/O and the client, against a scripted in-memory peer. Portable:
//! the Windows pipe is tested in zerphyx-platform.

// Fixture plumbing sits outside `#[test]` bodies.
#![allow(clippy::unwrap_used)]

use std::io::{self, Cursor, Read, Write};

use zerphyx_ipc::{
    Client, ClientError, Event, Frame, HEADER_LEN, MAX_PAYLOAD, Message, PROTOCOL_VERSION,
    ReadError, RejectReason, Request, Response, read_frame, write_frame,
};

/// A peer whose replies are fixed up front; whatever the client writes is
/// kept for inspection.
struct Scripted {
    replies: Cursor<Vec<u8>>,
    sent: Vec<u8>,
}

impl Scripted {
    fn new(frames: &[Frame]) -> Self {
        let mut replies = Vec::new();
        for frame in frames {
            replies.extend(frame.encode().unwrap());
        }
        Self {
            replies: Cursor::new(replies),
            sent: Vec::new(),
        }
    }

    /// The requests the client wrote, decoded.
    fn requests(&self) -> Vec<Frame> {
        let mut cursor = Cursor::new(self.sent.clone());
        let mut frames = Vec::new();
        while let Ok(frame) = read_frame(&mut cursor) {
            frames.push(frame);
        }
        frames
    }
}

impl Read for Scripted {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.replies.read(buf)
    }
}

impl Write for Scripted {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.sent.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Hands out its bytes one at a time, as a pipe may.
struct Trickle(Cursor<Vec<u8>>);

impl Read for Trickle {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match buf.first_mut() {
            Some(slot) => self.0.read(std::slice::from_mut(slot)),
            None => Ok(0),
        }
    }
}

#[test]
fn a_clean_end_between_frames_is_closed_and_mid_frame_is_an_error() {
    assert!(matches!(
        read_frame(Cursor::new(Vec::new())),
        Err(ReadError::Closed)
    ));

    let bytes = Frame::request(1, Request::GetStatus).encode().unwrap();
    for cut in [1, HEADER_LEN - 1, HEADER_LEN, bytes.len() - 1] {
        let result = read_frame(Cursor::new(bytes[..cut].to_vec()));
        assert!(
            matches!(&result, Err(ReadError::Io(error)) if error.kind() == io::ErrorKind::UnexpectedEof),
            "cut at {cut}: {result:?}"
        );
    }
}

#[test]
fn frames_arriving_a_byte_at_a_time_are_reassembled() {
    let frame = Frame::response(4, Response::Ack);
    let decoded = read_frame(Trickle(Cursor::new(frame.encode().unwrap()))).unwrap();
    assert_eq!(decoded, frame);
}

#[test]
fn an_oversized_header_is_refused_before_reading_on() {
    // Only a header, claiming a huge payload. Reading on would hit the end
    // of the stream (an Io error); refusing from the header is Decode.
    let mut head = Vec::new();
    head.extend((MAX_PAYLOAD + 1).to_le_bytes());
    head.extend(1_u16.to_le_bytes());
    head.extend(0_u16.to_le_bytes());
    head.extend(1_u32.to_le_bytes());
    assert!(matches!(
        read_frame(Cursor::new(head)),
        Err(ReadError::Decode(_))
    ));
}

#[test]
fn the_handshake_sends_this_builds_version() {
    let peer = Scripted::new(&[Frame::response(1, Response::Ack)]);
    let client = Client::handshake(peer).unwrap();
    drop(client);
}

#[test]
fn requests_carry_increasing_ids_and_events_are_set_aside() {
    let mut peer = Scripted::new(&[
        Frame::response(1, Response::Ack),
        Frame::event(Event::GameDetected {
            process_name: "game.exe".to_owned(),
            pid: 1,
        }),
        Frame::response(2, Response::Ack),
    ]);
    let mut client = Client::handshake(&mut peer).unwrap();
    assert_eq!(client.call(Request::Deactivate).unwrap(), Response::Ack);
    assert_eq!(client.take_events().len(), 1);
    assert!(client.take_events().is_empty());
    drop(client);

    let sent = peer.requests();
    assert_eq!(sent.len(), 2);
    assert_eq!(
        sent[0],
        Frame::request(
            1,
            Request::Hello {
                protocol_version: PROTOCOL_VERSION
            }
        )
    );
    assert_eq!(sent[1], Frame::request(2, Request::Deactivate));
}

#[test]
fn a_version_mismatch_ends_the_handshake() {
    let peer = Scripted::new(&[Frame::response(
        1,
        Response::Reject {
            reason: RejectReason::VersionMismatch,
            detail: "service speaks 2".to_owned(),
        },
    )]);
    assert!(matches!(
        Client::handshake(peer),
        Err(ClientError::Rejected {
            reason: RejectReason::VersionMismatch,
            ..
        })
    ));
}

#[test]
fn a_hello_answered_with_anything_but_ack_is_a_protocol_error() {
    let peer = Scripted::new(&[Frame::response(1, Response::JournalHistory(Vec::new()))]);
    assert!(matches!(
        Client::handshake(peer),
        Err(ClientError::Protocol(_))
    ));
}

#[test]
fn a_response_to_another_request_is_a_protocol_error() {
    let peer = Scripted::new(&[
        Frame::response(1, Response::Ack),
        Frame::response(9, Response::Ack),
    ]);
    let mut client = Client::handshake(peer).unwrap();
    assert!(matches!(
        client.call(Request::GetStatus),
        Err(ClientError::Protocol(_))
    ));
}

#[test]
fn a_request_from_the_service_is_a_protocol_error() {
    let peer = Scripted::new(&[
        Frame::response(1, Response::Ack),
        Frame::request(5, Request::Deactivate),
    ]);
    let mut client = Client::handshake(peer).unwrap();
    assert!(matches!(
        client.call(Request::GetStatus),
        Err(ClientError::Protocol(_))
    ));
}

#[test]
fn the_service_hanging_up_mid_call_is_reported() {
    let peer = Scripted::new(&[Frame::response(1, Response::Ack)]);
    let mut client = Client::handshake(peer).unwrap();
    assert!(matches!(
        client.call(Request::GetStatus),
        Err(ClientError::Read(ReadError::Closed))
    ));
}

#[test]
fn write_frame_writes_exactly_the_encoded_frame() {
    let frame = Frame::event(Event::LogLine {
        level: "Info".to_owned(),
        message: "x".to_owned(),
    });
    let mut out = Vec::new();
    write_frame(&mut out, &frame).unwrap();
    assert_eq!(out, frame.encode().unwrap());
    assert_eq!(
        read_frame(Cursor::new(out)).unwrap().message,
        Message::Event(Event::LogLine {
            level: "Info".to_owned(),
            message: "x".to_owned(),
        })
    );
}
