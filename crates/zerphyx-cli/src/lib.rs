//! `zerphyx-cli`: the whole command set of the protocol, with no UI.
//!
//! Portable: [`parse`] reads the command line and [`execute`] runs one
//! command over any connected [`Client`], writing what the user sees to
//! any `Write`. Only `main` opens the real pipe and checks its server
//! (`zerphyx-peer`) before the handshake, so nothing is sent to a process
//! that is not the service.

#![forbid(unsafe_code)]

use std::fmt;
use std::io::{self, Read, Write};
use std::time::Duration;

use zerphyx_ipc::{
    Client, ClientError, Event, ProfileList, Request, Response, ServiceState, SessionState,
    SessionSummary, Status, TransactionReport,
};
use zerphyx_peer::Expected;

pub const USAGE: &str = "\
usage: zerphyx-cli [OPTIONS] COMMAND

commands:
  status                 what the service is doing and what is active
  profiles               the profiles the service knows; * marks the selected one
  select PROFILE         choose the profile `activate` uses by default
  activate [PROFILE]     apply PROFILE (default: the selected one) as one transaction
  deactivate             roll back the active optimization
  history [LIMIT]        the most recent sessions in the journal (default 10)
  rollback SESSION       roll back the session SESSION
  help                   this text

options:
  --pipe NAME            the pipe to connect to (default \\\\.\\pipe\\zerphyx)
  --service NAME         the SCM name of the service that must serve the pipe
                         (default Zerphyx)
  --console-service      accept `zerphyxd --console` instead of the installed
                         service: an elevated zerphyxd.exe
  --timeout SECONDS      how long to wait while the pipe is busy (default 10)
  -v, --verbose          also print the events the service sent

exit status: 0 done, 1 failed or refused, 2 usage error,
             3 a rollback did not complete (something is still applied)";

/// One command of the CLI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Status,
    Profiles,
    Select(String),
    /// `None`: the profile the service has selected.
    Activate(Option<String>),
    Deactivate,
    History(u32),
    Rollback(String),
    Help,
}

/// The parsed command line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    pub pipe: String,
    /// What must be serving the pipe.
    pub server: Expected,
    pub timeout: Duration,
    pub verbose: bool,
    pub command: Command,
}

/// A command line that cannot be run. Printed with [`USAGE`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsageError(pub String);

impl fmt::Display for UsageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for UsageError {}

fn usage(message: impl Into<String>) -> UsageError {
    UsageError(message.into())
}

const DEFAULT_HISTORY: u32 = 10;
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(10);

/// Parses the arguments after the program name. Options may come before or
/// after the command.
pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Options, UsageError> {
    let mut pipe = zerphyx_ipc::PIPE_NAME.to_owned();
    let mut service: Option<String> = None;
    let mut console = false;
    let mut timeout = DEFAULT_TIMEOUT;
    let mut verbose = false;
    let mut words = Vec::new();

    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        let mut value = |flag: &str| {
            iter.next()
                .filter(|value| !value.is_empty())
                .ok_or_else(|| usage(format!("{flag} needs a value")))
        };
        match arg.as_str() {
            "--pipe" => pipe = value("--pipe")?,
            "--service" => service = Some(value("--service")?),
            "--console-service" => console = true,
            "--timeout" => {
                let seconds = value("--timeout")?;
                let seconds: u64 = seconds.parse().map_err(|_| {
                    usage(format!("--timeout: {seconds:?} is not a number of seconds"))
                })?;
                timeout = Duration::from_secs(seconds);
            }
            "-v" | "--verbose" => verbose = true,
            "-h" | "--help" => words.push("help".to_owned()),
            flag if flag.starts_with('-') && flag.len() > 1 => {
                return Err(usage(format!("unknown option {flag}")));
            }
            _ => words.push(arg),
        }
    }

    let server = match (service, console) {
        (Some(_), true) => {
            return Err(usage("--service and --console-service exclude each other"));
        }
        (Some(name), false) => Expected::Service { name },
        (None, true) => Expected::Console,
        (None, false) => Expected::service(),
    };

    Ok(Options {
        pipe,
        server,
        timeout,
        verbose,
        command: command(&words)?,
    })
}

fn command(words: &[String]) -> Result<Command, UsageError> {
    let Some((name, rest)) = words.split_first() else {
        return Err(usage("no command given"));
    };
    let none = |command: Command| {
        if rest.is_empty() {
            Ok(command)
        } else {
            Err(usage(format!("{name} takes no argument")))
        }
    };
    let one = || match rest {
        [value] => Ok(value.clone()),
        [] => Err(usage(format!("{name} needs an argument"))),
        _ => Err(usage(format!("{name} takes one argument"))),
    };
    match name.as_str() {
        "status" => none(Command::Status),
        "profiles" => none(Command::Profiles),
        "select" => one().map(Command::Select),
        "activate" => match rest {
            [] => Ok(Command::Activate(None)),
            [profile] => Ok(Command::Activate(Some(profile.clone()))),
            _ => Err(usage("activate takes at most one profile")),
        },
        "deactivate" => none(Command::Deactivate),
        "history" => match rest {
            [] => Ok(Command::History(DEFAULT_HISTORY)),
            [limit] => limit
                .parse()
                .ok()
                .filter(|&limit| limit > 0)
                .map(Command::History)
                .ok_or_else(|| usage(format!("history: {limit:?} is not a positive number"))),
            _ => Err(usage("history takes at most one limit")),
        },
        "rollback" => one().map(Command::Rollback),
        "help" => Ok(Command::Help),
        other => Err(usage(format!("unknown command {other:?}"))),
    }
}

/// How a command ended, as the exit status reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Done,
    /// The service refused, or the transaction failed and was undone.
    Failed,
    /// A rollback left something applied: the one case the user must be
    /// told about loudly.
    RollbackIncomplete,
}

impl Outcome {
    /// The process exit status. 2 is taken by usage errors.
    #[must_use]
    pub const fn exit_code(self) -> u8 {
        match self {
            Self::Done => 0,
            Self::Failed => 1,
            Self::RollbackIncomplete => 3,
        }
    }
}

/// Why a command could not run to an answer.
#[derive(Debug)]
pub enum Failure {
    /// Talking to the service failed, or it refused the request.
    Client(ClientError),
    /// The output could not be written.
    Output(io::Error),
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Client(ClientError::Rejected { reason, detail }) => {
                write!(f, "the service refused: {detail} ({reason:?})")
            }
            Self::Client(error) => error.fmt(f),
            Self::Output(error) => write!(f, "cannot write output: {error}"),
        }
    }
}

impl std::error::Error for Failure {}

impl From<ClientError> for Failure {
    fn from(error: ClientError) -> Self {
        Self::Client(error)
    }
}

impl From<io::Error> for Failure {
    fn from(error: io::Error) -> Self {
        Self::Output(error)
    }
}

fn unexpected(request: &str, response: &Response) -> Failure {
    Failure::Client(ClientError::Protocol(format!(
        "{request} answered with {response:?}"
    )))
}

/// Runs `command` over `client` and writes the answer to `out`.
/// [`Command::Help`] is answered without the service; `main` never connects
/// for it.
pub fn execute<S: Read + Write>(
    client: &mut Client<S>,
    command: &Command,
    out: &mut dyn Write,
) -> Result<Outcome, Failure> {
    match command {
        Command::Help => {
            writeln!(out, "{USAGE}")?;
            Ok(Outcome::Done)
        }
        Command::Status => match client.call(Request::GetStatus)? {
            Response::Status(status) => {
                write_status(out, &status)?;
                Ok(Outcome::Done)
            }
            other => Err(unexpected("GetStatus", &other)),
        },
        Command::Profiles => {
            let list = profiles(client)?;
            for profile in &list.profiles {
                let mark = if profile.eq_ignore_ascii_case(&list.selected) {
                    '*'
                } else {
                    ' '
                };
                writeln!(out, "{mark} {profile}")?;
            }
            Ok(Outcome::Done)
        }
        Command::Select(name) => match client.call(Request::SetProfile { name: name.clone() })? {
            Response::Ack => {
                writeln!(out, "selected {name}")?;
                Ok(Outcome::Done)
            }
            other => Err(unexpected("SetProfile", &other)),
        },
        Command::Activate(name) => {
            let name = match name {
                Some(name) => name.clone(),
                None => profiles(client)?.selected,
            };
            let response = client.call(Request::ActivateProfile { name: name.clone() })?;
            let Response::TransactionResult(report) = response else {
                return Err(unexpected("ActivateProfile", &response));
            };
            write_activation(out, &name, &report)
        }
        Command::Deactivate => {
            let response = client.call(Request::Deactivate)?;
            let Response::TransactionResult(report) = response else {
                return Err(unexpected("Deactivate", &response));
            };
            write_rollback(out, &report)
        }
        Command::Rollback(session_id) => {
            let response = client.call(Request::ForceRollback {
                session_id: session_id.clone(),
            })?;
            let Response::TransactionResult(report) = response else {
                return Err(unexpected("ForceRollback", &response));
            };
            write_rollback(out, &report)
        }
        Command::History(limit) => {
            let response = client.call(Request::GetJournalHistory { limit: *limit })?;
            let Response::JournalHistory(sessions) = response else {
                return Err(unexpected("GetJournalHistory", &response));
            };
            if sessions.is_empty() {
                writeln!(out, "no sessions in the journal")?;
            }
            for session in &sessions {
                writeln!(out, "{}", session_line(session))?;
            }
            Ok(Outcome::Done)
        }
    }
}

fn profiles<S: Read + Write>(client: &mut Client<S>) -> Result<ProfileList, Failure> {
    match client.call(Request::ListProfiles)? {
        Response::ProfileList(list) => Ok(list),
        other => Err(unexpected("ListProfiles", &other)),
    }
}

const fn service_state(state: ServiceState) -> &'static str {
    match state {
        ServiceState::Idle => "idle",
        ServiceState::Busy => "busy",
        ServiceState::Active => "active",
        ServiceState::Recovering => "recovering",
    }
}

const fn session_state(state: SessionState) -> &'static str {
    match state {
        SessionState::Active => "active",
        SessionState::Committed => "committed",
        SessionState::Restored => "restored",
        SessionState::Failed => "failed",
        SessionState::Crashed => "crashed",
        SessionState::Recovered => "recovered",
    }
}

fn session_line(session: &SessionSummary) -> String {
    format!(
        "{}  {}  {}  {} mutation(s)  started {} (unix)",
        session.id,
        session.profile,
        session_state(session.state),
        session.mutations,
        session.started_unix
    )
}

fn write_status(out: &mut dyn Write, status: &Status) -> io::Result<()> {
    writeln!(out, "service:  {}", service_state(status.state))?;
    writeln!(out, "selected: {}", status.selected_profile)?;
    match &status.active_session {
        Some(session) => writeln!(out, "active:   {}", session_line(session)),
        None => writeln!(out, "active:   nothing"),
    }
}

fn write_results(out: &mut dyn Write, report: &TransactionReport) -> io::Result<()> {
    for line in &report.results {
        let mark = if line.success { "ok  " } else { "FAIL" };
        writeln!(out, "  {mark} {}: {}", line.action, line.message)?;
    }
    Ok(())
}

fn write_activation(
    out: &mut dyn Write,
    name: &str,
    report: &TransactionReport,
) -> Result<Outcome, Failure> {
    let session = &report.session;
    let outcome = if report.success {
        writeln!(
            out,
            "activated {} (session {}, {} mutation(s))",
            session.profile, session.id, session.mutations
        )?;
        Outcome::Done
    } else if !report.rollback_complete {
        writeln!(
            out,
            "activation of {name} FAILED and its rollback DID NOT COMPLETE: \
             some changes are still applied (session {})",
            session.id
        )?;
        Outcome::RollbackIncomplete
    } else if report.rolled_back {
        writeln!(
            out,
            "activation of {name} failed; everything it changed was rolled back (session {})",
            session.id
        )?;
        Outcome::Failed
    } else {
        writeln!(
            out,
            "activation of {name} failed before anything was changed (session {})",
            session.id
        )?;
        Outcome::Failed
    };
    write_results(out, report)?;
    Ok(outcome)
}

fn write_rollback(out: &mut dyn Write, report: &TransactionReport) -> Result<Outcome, Failure> {
    let session = &report.session;
    let outcome = if !report.rollback_complete {
        writeln!(
            out,
            "the rollback of session {} DID NOT COMPLETE: some changes are still applied",
            session.id
        )?;
        Outcome::RollbackIncomplete
    } else if report.success {
        writeln!(
            out,
            "deactivated {} (session {} restored)",
            session.profile, session.id
        )?;
        Outcome::Done
    } else {
        writeln!(out, "the rollback of session {} failed", session.id)?;
        Outcome::Failed
    };
    write_results(out, report)?;
    Ok(outcome)
}

/// One event as `--verbose` prints it.
#[must_use]
pub fn event_line(event: &Event) -> String {
    match event {
        Event::StateChanged(status) => format!(
            "event: service is {} (selected {})",
            service_state(status.state),
            status.selected_profile
        ),
        Event::GameDetected { process_name, pid } => {
            format!("event: game started: {process_name} ({pid})")
        }
        Event::GameExited { process_name, pid } => {
            format!("event: game exited: {process_name} ({pid})")
        }
        Event::MutationApplied { kind, target } => format!("event: applied {kind} {target}"),
        Event::TransactionFailed { session_id, reason } => {
            format!("event: transaction {session_id} failed: {reason}")
        }
        Event::RecoveryCompleted {
            found,
            recovered,
            failed,
        } => format!("event: recovery: {found} found, {recovered} recovered, {failed} failed"),
        Event::LogLine { level, message } => format!("event: [{level}] {message}"),
    }
}
