//! What `zerphyxd` does, in either mode: secure the data directory, recover,
//! open the pipe, answer until stopped, end the active session.

use std::cell::Cell;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use zerphyx_core::{
    AdapterRegistry, Clock, LogLevel, LogSink, MutationAdapter, PolicyEngine, Privilege,
    SafetyValidator, Transaction,
};
use zerphyx_peer::signature::{KeyPin, built_in_signers};
use zerphyx_platform::{
    FileJournal, PipeListener, PipeSecurity, PowerAdapter, PrivilegeAdapter, ProcessAdapter,
    ProcessQuery, RegistryAdapter, ServiceRunStateAdapter, ServiceStartTypeAdapter, TimerAdapter,
    load_policy, prepare_data_directory,
};
use zerphyxd::connection::ClientTrust;
use zerphyxd::host::{Host, Ports};
use zerphyxd::server::{Command, Shared, run_host, serve};

pub const USAGE: &str = "usage: zerphyxd [--console] [--policy FILE] [--journal DIR] \
                         [--pipe NAME] [--log FILE] [--trust-signer PIN]... \
                         [--allow-unsigned-clients]";

/// The command line. Under the SCM the same flags come from the service's
/// `binPath`, which is how the tests point an installed service at a
/// throwaway journal and pipe.
#[derive(Debug)]
pub struct Options {
    pub console: bool,
    pub policy: PathBuf,
    pub journal: Option<PathBuf>,
    pub pipe: String,
    pub log: Option<PathBuf>,
    /// Signer keys trusted on top of the built-in list
    /// (`zerphyx-peer/trusted-signers.txt`).
    pub signers: Vec<KeyPin>,
    /// Accept clients without checking their signature. Development and
    /// tests only.
    pub allow_unsigned_clients: bool,
}

impl Options {
    pub fn parse(args: Vec<String>) -> Result<Self, String> {
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(PathBuf::from))
            .unwrap_or_default();
        let mut options = Self {
            console: false,
            policy: exe_dir.join("policy.toml"),
            journal: None,
            pipe: zerphyx_ipc::PIPE_NAME.to_owned(),
            log: None,
            signers: Vec::new(),
            allow_unsigned_clients: false,
        };
        let mut iter = args.into_iter();
        while let Some(flag) = iter.next() {
            let mut value = || iter.next().ok_or_else(|| format!("{flag} needs a value"));
            match flag.as_str() {
                "--console" => options.console = true,
                "--policy" => options.policy = PathBuf::from(value()?),
                "--journal" => options.journal = Some(PathBuf::from(value()?)),
                "--pipe" => options.pipe = value()?,
                "--log" => options.log = Some(PathBuf::from(value()?)),
                "--trust-signer" => options.signers.push(value()?.parse()?),
                "--allow-unsigned-clients" => options.allow_unsigned_clients = true,
                other => return Err(format!("unknown argument {other}\n{USAGE}")),
            }
        }
        Ok(options)
    }
}

/// Wall-clock time and session ids unique to this machine: time, process
/// and a counter, so two sessions in the same second still differ.
struct SystemClock {
    counter: Cell<u32>,
}

impl Clock for SystemClock {
    fn now_unix(&self) -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| {
                i64::try_from(elapsed.as_secs()).unwrap_or(i64::MAX)
            })
    }

    fn new_session_id(&self) -> String {
        let next = self.counter.get().wrapping_add(1);
        self.counter.set(next);
        format!("{}-{}-{next}", self.now_unix(), std::process::id())
    }
}

/// Until the Event Log sink lands: stderr, or the `--log` file. A service
/// has no console, so without `--log` its log goes nowhere.
enum Log {
    Stderr,
    File(Mutex<File>),
}

impl Log {
    fn open(path: Option<&PathBuf>) -> Result<Self, String> {
        let Some(path) = path else {
            return Ok(Self::Stderr);
        };
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .map(|file| Self::File(Mutex::new(file)))
            .map_err(|error| format!("cannot open {}: {error}", path.display()))
    }
}

impl LogSink for Log {
    fn log(&self, level: LogLevel, message: &str) {
        match self {
            Self::Stderr => eprintln!("[{level:?}] {message}"),
            Self::File(file) => {
                let mut file = file.lock().unwrap_or_else(PoisonError::into_inner);
                let _ = writeln!(file, "[{level:?}] {message}");
                let _ = file.flush();
            }
        }
    }
}

/// Which clients to accept. With no trusted signer at all the service
/// refuses to start: it could serve no one, and failing here says why.
fn client_trust(options: &Options) -> Result<ClientTrust, String> {
    if options.allow_unsigned_clients {
        return Ok(ClientTrust::AnyClient);
    }
    let mut signers = built_in_signers()?;
    signers.extend(options.signers.iter().copied());
    if signers.is_empty() {
        return Err(
            "no trusted client signer: this build's trusted-signers.txt is empty; \
                    pass --trust-signer PIN, or --allow-unsigned-clients for development \
                    (docs/SIGNING.md)"
                .to_owned(),
        );
    }
    Ok(ClientTrust::Signers(signers))
}

fn adapters() -> AdapterRegistry {
    let all: [Box<dyn MutationAdapter>; 6] = [
        Box::new(ServiceRunStateAdapter),
        Box::new(ServiceStartTypeAdapter),
        Box::new(RegistryAdapter),
        Box::new(PowerAdapter),
        Box::new(ProcessAdapter),
        Box::new(TimerAdapter::default()),
    ];
    let mut registry = AdapterRegistry::new();
    for adapter in all {
        registry.register(adapter);
    }
    registry
}

/// `--console`: runs until the process is ended. There is no stop path:
/// a console that is closed or killed ends like a crash, and the next start
/// rolls back what was left active -- which the end-to-end test relies on.
pub fn run_console(options: &Options) -> Result<(), String> {
    let (commands, inbox) = mpsc::channel();
    run(options, commands, &inbox, || {})
}

/// The service's whole life. `commands` and `inbox` are the host's channel:
/// whoever else holds a clone of `commands` stops the service by sending
/// [`Command::Stop`]. `running` is called once the pipe is open.
///
/// Returns once the host loop has ended -- which ends the active session --
/// and the listener has closed.
pub fn run(
    options: &Options,
    commands: Sender<Command>,
    inbox: &Receiver<Command>,
    running: impl FnOnce(),
) -> Result<(), String> {
    let log = Log::open(options.log.as_ref())?;
    let result = serve_until_stopped(options, &log, commands, inbox, running);
    if let (Err(reason), Log::File(_)) = (&result, &log) {
        // A service has no stderr; the caller's report would be lost.
        log.error(reason);
    }
    result
}

fn serve_until_stopped(
    options: &Options,
    log: &Log,
    commands: Sender<Command>,
    inbox: &Receiver<Command>,
    running: impl FnOnce(),
) -> Result<(), String> {
    // Every mutation needs it, and under the service DACL an unelevated
    // process could not create the pipe's second instance either.
    // LocalSystem passes.
    if !PrivilegeAdapter.is_elevated() {
        return Err("administrator rights are required".to_owned());
    }

    let trust = Arc::new(client_trust(options)?);
    match &*trust {
        ClientTrust::AnyClient => {
            log.warning("accepting unsigned clients (--allow-unsigned-clients): development only");
        }
        ClientTrust::Signers(keys) => {
            log.info(&format!(
                "accepting clients signed by {} key(s)",
                keys.len()
            ));
        }
    }

    let policy = load_policy(&options.policy)
        .map_err(|error| format!("{}: {}", options.policy.display(), error.message()))?;
    let journal_dir = match &options.journal {
        Some(dir) => dir.clone(),
        None => prepare_data_directory()?,
    };

    let clock = SystemClock {
        counter: Cell::new(0),
    };
    let safety = SafetyValidator::from_policy(&policy);
    let engine = PolicyEngine::new(policy);
    let processes = ProcessQuery;
    let ports = Ports {
        engine: &engine,
        safety: &safety,
        privilege: &PrivilegeAdapter,
        processes: &processes,
        log,
    };
    let transaction = Transaction::new(
        adapters(),
        Box::new(FileJournal::new(&journal_dir)),
        log,
        &clock,
    );
    let mut host = Host::new(ports, transaction);

    let report = host.start();
    log.info(&format!(
        "start-up: {} crashed and {} active session(s) found, {} failed",
        report.crashed.sessions_found,
        report.ended.sessions_found,
        report.crashed.sessions_failed + report.ended.sessions_failed
    ));

    let shared = Shared::new(host.status());
    let mut listener = PipeListener::bind(&options.pipe, PipeSecurity::service())
        .map_err(|error| format!("cannot open {}: {error}", options.pipe))?;
    let stop_listener = listener.stopper();
    log.info(&format!("listening on {}", options.pipe));

    // The host stays on this thread (its adapters are not Send); the
    // listener gets its own. If the listener ends on its own -- it failed --
    // it stops the host too, so the active session is still ended.
    let server = {
        let shared = Arc::clone(&shared);
        std::thread::spawn(move || {
            let result = serve(&mut listener, &commands, &shared, &trust);
            let _ = commands.send(Command::Stop);
            result
        })
    };
    running();
    run_host(&mut host, inbox, &shared);
    log.info("stopped");

    stop_listener.stop();
    server
        .join()
        .map_err(|_| "the listener thread panicked".to_owned())?
        .map_err(|error| format!("listener failed: {error}"))
}
