//! `zerphyxd --console`: the service in the foreground, for development and
//! tests. Running under the Service Control Manager comes next; the work
//! done is the same.
//!
//! Start-up order matters: the data directory is secured and recovery runs
//! BEFORE the pipe exists, so no client can ask for anything while the
//! machine may still hold a crashed or left-over transaction.

#![allow(clippy::print_stderr)] // a console program reports on stderr

#[cfg(not(windows))]
fn main() -> std::process::ExitCode {
    eprintln!("zerphyxd runs on Windows only");
    std::process::ExitCode::FAILURE
}

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    match console::run(std::env::args().skip(1).collect()) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(reason) => {
            eprintln!("zerphyxd: {reason}");
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(windows)]
mod console {
    use std::cell::Cell;
    use std::path::PathBuf;
    use std::sync::mpsc;
    use std::time::{SystemTime, UNIX_EPOCH};

    use zerphyx_core::{
        AdapterRegistry, Clock, LogLevel, LogSink, MutationAdapter, PolicyEngine, Privilege,
        SafetyValidator, Transaction,
    };
    use zerphyx_platform::{
        FileJournal, PipeListener, PipeSecurity, PowerAdapter, PrivilegeAdapter, ProcessAdapter,
        ProcessQuery, RegistryAdapter, ServiceRunStateAdapter, ServiceStartTypeAdapter,
        TimerAdapter, load_policy, prepare_data_directory,
    };
    use zerphyxd::host::{Host, Ports};
    use zerphyxd::server::{Shared, run_host, serve};

    struct Options {
        policy: PathBuf,
        journal: Option<PathBuf>,
        pipe: String,
    }

    fn parse(args: Vec<String>) -> Result<Options, String> {
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(PathBuf::from))
            .unwrap_or_default();
        let mut options = Options {
            policy: exe_dir.join("policy.toml"),
            journal: None,
            pipe: zerphyx_ipc::PIPE_NAME.to_owned(),
        };
        let mut console = false;
        let mut iter = args.into_iter();
        while let Some(flag) = iter.next() {
            let mut value = || iter.next().ok_or_else(|| format!("{flag} needs a value"));
            match flag.as_str() {
                "--console" => console = true,
                "--policy" => options.policy = PathBuf::from(value()?),
                "--journal" => options.journal = Some(PathBuf::from(value()?)),
                "--pipe" => options.pipe = value()?,
                other => return Err(format!("unknown argument {other}")),
            }
        }
        if !console {
            return Err(
                "running under the Service Control Manager is not implemented yet; \
                 use --console [--policy FILE] [--journal DIR] [--pipe NAME]"
                    .to_owned(),
            );
        }
        Ok(options)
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

    /// Until the Event Log sink lands, the console is the log.
    struct StderrLog;

    impl LogSink for StderrLog {
        fn log(&self, level: LogLevel, message: &str) {
            eprintln!("[{level:?}] {message}");
        }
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

    pub fn run(args: Vec<String>) -> Result<(), String> {
        let options = parse(args)?;
        // Every mutation needs it, and under the service DACL an unelevated
        // process could not create the pipe's second instance either.
        if !PrivilegeAdapter.is_elevated() {
            return Err("administrator rights are required".to_owned());
        }

        let policy = load_policy(&options.policy)
            .map_err(|error| format!("{}: {}", options.policy.display(), error.message()))?;
        let journal_dir = match options.journal {
            Some(dir) => dir,
            None => prepare_data_directory()?,
        };

        let log = StderrLog;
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
            log: &log,
        };
        let transaction = Transaction::new(
            adapters(),
            Box::new(FileJournal::new(&journal_dir)),
            &log,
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
        log.info(&format!("listening on {}", options.pipe));

        let (commands, inbox) = mpsc::channel();
        // The host stays on this thread (its adapters are not Send); the
        // listener gets its own.
        let server = {
            let shared = std::sync::Arc::clone(&shared);
            std::thread::spawn(move || serve(&mut listener, &commands, &shared))
        };
        run_host(&mut host, &inbox, &shared);

        server
            .join()
            .map_err(|_| "the listener thread panicked".to_owned())?
            .map_err(|error| format!("listener failed: {error}"))
    }
}
