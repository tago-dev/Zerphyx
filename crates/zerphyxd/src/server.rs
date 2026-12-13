//! The pipe loop.
//!
//! Threads:
//!
//! * **host** -- owns the [`Host`] (its adapters are not `Send`, so it never
//!   moves) and answers [`Command`]s one at a time from a channel. Built and
//!   run by the caller on a thread of its own, via [`run_host`].
//! * **listener** -- [`serve`]: accepts clients until stopped.
//! * per client, a **reader** that gates requests and waits for answers, and
//!   a **writer** that owns every write to the pipe. Responses and events
//!   both go through the writer's bounded queue, so frames never interleave
//!   and a client that stops reading cannot block the host: when its queue
//!   is full it is dropped from the event list and disconnected.
//!
//! `GetStatus` is answered from a snapshot, so it works while a transaction
//! runs. A second mutating request while one runs is refused with `Busy`
//! rather than queued behind it.

use std::io;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::sync::{Arc, Mutex, PoisonError};

use zerphyx_ipc::{
    Event, Frame, Message, RejectReason, Request, Response, ServiceState, Status, read_frame,
    write_frame,
};
use zerphyx_platform::{PipeConnection, PipeListener};

use crate::connection::{Admission, Authorization, Caller, ClientTrust, Gate};
use crate::host::Host;

/// Frames queued for one client before it counts as not reading.
const CLIENT_QUEUE: usize = 64;

/// What the host thread is asked to do.
#[derive(Debug)]
pub enum Command {
    /// A request that passed the gate, with where to send the answer.
    Request {
        request: Request,
        reply: Sender<Response>,
    },
    /// The service is stopping: answer nothing more, end the active session.
    /// Sent by the SCM control handler, or by the listener when it fails.
    Stop,
}

/// What every thread shares.
#[derive(Debug)]
pub struct Shared {
    status: Mutex<Status>,
    busy: AtomicBool,
    subscribers: Mutex<Vec<(u64, SyncSender<Frame>)>>,
    next_subscriber: AtomicU64,
}

impl Shared {
    #[must_use]
    pub fn new(status: Status) -> Arc<Self> {
        Arc::new(Self {
            status: Mutex::new(status),
            busy: AtomicBool::new(false),
            subscribers: Mutex::new(Vec::new()),
            next_subscriber: AtomicU64::new(0),
        })
    }

    /// The last published status, with `Busy` while a transaction runs.
    #[must_use]
    pub fn status(&self) -> Status {
        let mut status = self
            .status
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if self.busy.load(Ordering::Acquire) {
            status.state = ServiceState::Busy;
        }
        status
    }

    /// Claims the one change that may run at a time; `None` if one already
    /// runs. While held, the status reads `Busy`.
    pub fn begin_change(&self) -> Option<ChangeGuard<'_>> {
        (!self.busy.swap(true, Ordering::AcqRel)).then(|| ChangeGuard(&self.busy))
    }

    fn publish(&self, status: Status) {
        *self.status.lock().unwrap_or_else(PoisonError::into_inner) = status.clone();
        self.broadcast(&Event::StateChanged(status));
    }

    /// Sends `event` to every greeted client; a client whose queue is full
    /// or gone is dropped.
    pub fn broadcast(&self, event: &Event) {
        let frame = Frame::event(event.clone());
        self.subscribers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|(_, client)| client.try_send(frame.clone()).is_ok());
    }

    fn subscribe(&self, client: SyncSender<Frame>) -> u64 {
        let id = self.next_subscriber.fetch_add(1, Ordering::Relaxed);
        self.subscribers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((id, client));
        id
    }

    /// Without this, the copy of a gone client's sender kept here would
    /// hold its queue open and its writer thread alive.
    fn unsubscribe(&self, id: u64) {
        self.subscribers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|(subscriber, _)| *subscriber != id);
    }
}

/// Answers commands until [`Command::Stop`] or until every sender is gone.
/// Publishes the status after each change, so `GetStatus` and
/// `StateChanged` follow every change.
///
/// However the loop ends, the active session is ended before this returns:
/// an optimization never outlives the service. A change already running
/// finishes first -- the host takes one command at a time.
pub fn run_host(host: &mut Host<'_>, commands: &Receiver<Command>, shared: &Shared) {
    shared.publish(host.status());
    for command in commands {
        let Command::Request { request, reply } = command else {
            break;
        };
        let mutating = request.is_mutating();
        let response = host.handle(request);
        if mutating {
            shared.publish(host.status());
        }
        let _ = reply.send(response);
    }
    // Requests that reach the channel from here on are dropped unanswered
    // with it; their clients read "the service stopped while answering".
    if host.stop().is_some() {
        shared.publish(host.status());
    }
}

/// Accepts clients until the listener is stopped, one thread pair each.
/// Each client's signature is checked against `trust` as it connects.
pub fn serve(
    listener: &mut PipeListener,
    commands: &Sender<Command>,
    shared: &Arc<Shared>,
    trust: &Arc<ClientTrust>,
) -> io::Result<()> {
    loop {
        let connection = match listener.accept() {
            Ok(connection) => Arc::new(connection),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => return Ok(()),
            Err(error) => return Err(error),
        };
        let commands = commands.clone();
        let shared = Arc::clone(shared);
        let trust = Arc::clone(trust);
        std::thread::spawn(move || client(&connection, &commands, &shared, &trust));
    }
}

/// Marks a change in progress; clears the mark however the change ends.
#[derive(Debug)]
pub struct ChangeGuard<'a>(&'a AtomicBool);

impl Drop for ChangeGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

/// Level 2 of ARCHITECTURE.md, "Security": the image of the process that
/// connected must be signed by a trusted key. Checked once, on this
/// client's own thread, so a slow check delays no one else.
fn authorize(caller: &Caller, trust: &ClientTrust) -> Authorization {
    match trust {
        ClientTrust::AnyClient => Authorization::Unchecked,
        ClientTrust::Signers(keys) => match zerphyx_peer::verify_client(caller.pid, keys) {
            Ok(()) => Authorization::Verified,
            Err(refusal) => Authorization::Refused(refusal.to_string()),
        },
    }
}

fn client(
    connection: &Arc<PipeConnection>,
    commands: &Sender<Command>,
    shared: &Shared,
    trust: &ClientTrust,
) {
    let caller = Caller {
        pid: connection.client_pid(),
        session_id: connection.client_session(),
    };
    let authorization = authorize(&caller, trust);
    let (outbox, queue) = mpsc::sync_channel::<Frame>(CLIENT_QUEUE);
    let writer = {
        let connection = Arc::clone(connection);
        std::thread::spawn(move || {
            for frame in queue {
                if write_frame(&*connection, &frame).is_err() {
                    break;
                }
            }
            // Wake the reader if the client is gone or not reading.
            connection.cancel();
        })
    };

    let mut gate = Gate::new(authorization);
    let mut subscription = None;
    // Closed, failed or malformed all end the loop: a stream cannot be
    // resynchronized after a bad frame.
    while let Ok(frame) = read_frame(&**connection) {
        let id = frame.correlation_id;
        let Message::Request(request) = frame.message else {
            break; // a client sends requests only
        };

        let (response, close) = match gate.admit(&request, &caller) {
            Admission::Answer(response) => {
                if gate.greeted() && subscription.is_none() {
                    subscription = Some(shared.subscribe(outbox.clone()));
                }
                (response, false)
            }
            Admission::Close(response) => (response, true),
            Admission::Forward => (forward(request, commands, shared), false),
        };
        if outbox.send(Frame::response(id, response)).is_err() || close {
            break;
        }
    }
    if let Some(id) = subscription {
        shared.unsubscribe(id);
    }
    drop(outbox);
    let _ = writer.join();
}

fn forward(request: Request, commands: &Sender<Command>, shared: &Shared) -> Response {
    if request == Request::GetStatus {
        return Response::Status(shared.status());
    }
    let _change = if request.is_mutating() {
        let Some(change) = shared.begin_change() else {
            return Response::Reject {
                reason: RejectReason::Busy,
                detail: "another change is in progress".to_owned(),
            };
        };
        Some(change)
    } else {
        None
    };

    let (reply, answer) = mpsc::channel();
    if commands.send(Command::Request { request, reply }).is_err() {
        return internal("the service is shutting down");
    }
    answer
        .recv()
        .unwrap_or_else(|_| internal("the service stopped while answering"))
}

fn internal(detail: &str) -> Response {
    Response::Reject {
        reason: RejectReason::Internal,
        detail: detail.to_owned(),
    }
}
