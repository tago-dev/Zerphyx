//! The process that dies. Port of `tests/crash/crash_harness.cpp`.
//!
//! `tests/crash.rs` runs this with `--kill-at N`; every boundary of the
//! transaction ticks a counter, and at tick N the process calls
//! `TerminateProcess` on itself: no unwinding, no destructors, no flush. That
//! is the only faithful simulation of a power loss or `taskkill /f` -- a
//! panic would still let the journal close cleanly on the way out, and
//! closing cleanly is exactly what a crash does not do.
//!
//! Modes:
//!
//! * `run`     -- one transaction, killed at boundary `--kill-at` (0 = never)
//! * `recover` -- what a restarted service does: `RecoveryManager` on the
//!   journal directory
//! * `sleep`   -- a long-lived process for the priority mutation to target;
//!   it must outlive the crashing harness, or recovery would find nothing to
//!   restore and the priority path would silently go untested
//! * `service` -- run as the throwaway Windows service the elevated gate
//!   stops and restarts (started by the SCM, never by hand)
//!
//! `--service NAME` adds that service to the plan of `run`, and to what the
//! guard of `recover` permits.
//!
//! This is a test tool, so it prints: results to stdout for the driver,
//! log lines to stderr for whoever reads a failing run.

#![allow(clippy::print_stdout, clippy::print_stderr)]

#[cfg(not(windows))]
fn main() {
    eprintln!("the crash harness drives Win32 and runs on Windows only");
    std::process::exit(64);
}

#[cfg(windows)]
fn main() {
    std::process::exit(harness::main());
}

#[cfg(windows)]
mod harness {
    use std::cell::Cell;
    use std::path::PathBuf;
    use std::rc::Rc;
    use std::time::Duration;

    use windows::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
    use zerphyx_core::{
        ActionResult, AdapterRegistry, Clock, Journal, LogLevel, LogSink, Mutation,
        MutationAdapter, MutationKind, MutationStatus, MutationValue, OptimizationSession,
        RecoveryManager, SessionStatus, TargetGuard, Transaction,
    };
    use zerphyx_crashtest::{CRASH_EXIT_CODE, scratch};
    use zerphyx_platform::service_adapter::SERVICE_DISABLED;
    use zerphyx_platform::{
        FileJournal, PowerAdapter, ProcessAdapter, RegistryAdapter, ServiceRunStateAdapter,
        ServiceStartTypeAdapter, TimerAdapter,
    };

    // -----------------------------------------------------------------------
    // The kill switch
    // -----------------------------------------------------------------------

    /// Counts boundaries; dies on the one the driver asked for.
    #[derive(Debug)]
    struct CrashInjector {
        kill_at: u32,
        count: Cell<u32>,
    }

    impl CrashInjector {
        fn tick(&self) {
            let count = self.count.get() + 1;
            self.count.set(count);
            if count == self.kill_at {
                // SAFETY: terminating the current process via its
                // pseudo-handle. Nothing runs after this, by design: the
                // journal handle is never closed, and what survives is only
                // what sync_all already pushed to the disk.
                let _ = unsafe { TerminateProcess(GetCurrentProcess(), CRASH_EXIT_CODE) };
            }
        }
    }

    // -----------------------------------------------------------------------
    // Decorators that place the boundaries
    // -----------------------------------------------------------------------
    //
    // A tick before AND after each durable operation. Dying before a write
    // means the record never existed; dying after means recovery will see it.
    // The nastiest case in the system -- a change applied to the machine but
    // not yet marked Applied in the journal -- lives between an adapter's
    // "after" tick and the journal's "before" tick, and only a sweep that
    // stops at both ever visits it.

    struct CrashingJournal {
        inner: FileJournal,
        crash: Rc<CrashInjector>,
    }

    impl Journal for CrashingJournal {
        fn begin(&mut self, session_id: &str, profile_name: &str) -> ActionResult {
            self.crash.tick();
            let result = self.inner.begin(session_id, profile_name);
            self.crash.tick();
            result
        }

        fn append_all(&mut self, mutations: &[Mutation]) -> ActionResult {
            self.crash.tick();
            let result = self.inner.append_all(mutations);
            self.crash.tick();
            result
        }

        fn mark(&mut self, index: usize, status: MutationStatus) -> ActionResult {
            self.crash.tick();
            let result = self.inner.mark(index, status);
            self.crash.tick();
            result
        }

        fn resume(&mut self, session_id: &str) -> ActionResult {
            self.inner.resume(session_id)
        }

        fn commit(&mut self, final_status: SessionStatus) -> ActionResult {
            self.crash.tick();
            let result = self.inner.commit(final_status);
            self.crash.tick();
            result
        }

        fn load_incomplete(&mut self) -> Vec<OptimizationSession> {
            self.inner.load_incomplete()
        }

        fn load_active(&mut self) -> Vec<OptimizationSession> {
            self.inner.load_active()
        }
    }

    struct CrashingAdapter {
        inner: Box<dyn MutationAdapter>,
        crash: Rc<CrashInjector>,
    }

    impl MutationAdapter for CrashingAdapter {
        fn kind(&self) -> MutationKind {
            self.inner.kind()
        }

        // Capture is read-only by contract: a crash inside it cannot leave
        // the machine changed, so it needs no boundary. Verify likewise.
        fn capture(&mut self, mutation: &mut Mutation) -> ActionResult {
            self.inner.capture(mutation)
        }

        fn apply(&mut self, mutation: &Mutation) -> ActionResult {
            self.crash.tick();
            let result = self.inner.apply(mutation);
            self.crash.tick();
            result
        }

        fn verify(&mut self, mutation: &Mutation) -> ActionResult {
            self.inner.verify(mutation)
        }

        fn revert(&mut self, mutation: &Mutation) -> ActionResult {
            self.crash.tick();
            let result = self.inner.revert(mutation);
            self.crash.tick();
            result
        }
    }

    // -----------------------------------------------------------------------
    // Ports the gate needs but the service does not ship yet (R3)
    // -----------------------------------------------------------------------

    /// Fixed time and session id: the sweep must be reproducible, and the
    /// driver must know which journal file to decode.
    struct FixedClock(String);

    impl Clock for FixedClock {
        fn now_unix(&self) -> i64 {
            1_700_000_000
        }

        fn new_session_id(&self) -> String {
            self.0.clone()
        }
    }

    struct StderrLog;

    impl LogSink for StderrLog {
        fn log(&self, level: LogLevel, message: &str) {
            eprintln!("[{level:?}] {message}");
        }
    }

    /// Recovery permits exactly what this harness's plan can contain -- a
    /// narrower guard than the real policy (which would refuse the HKCU
    /// scratch key and the throwaway service), never a permit-all.
    struct GateGuard {
        service: Option<String>,
    }

    impl TargetGuard for GateGuard {
        fn permits(&self, mutation: &Mutation) -> bool {
            match mutation.kind {
                MutationKind::RegistryValue => scratch::is_scratch_target(&mutation.target),
                MutationKind::PowerPlan => mutation.target == "active_scheme",
                MutationKind::TimerResolution => mutation.target == "system",
                MutationKind::ProcessPriority => true, // the adapter checks identity
                MutationKind::ServiceStartType | MutationKind::ServiceRunState => {
                    self.service.as_deref() == Some(mutation.target.as_str())
                }
            }
        }
    }

    // -----------------------------------------------------------------------
    // The plan
    // -----------------------------------------------------------------------

    /// Every revert path that behaves differently, on every adapter: restore
    /// a number, restore a string, delete a value that was not there,
    /// re-apply the power scheme (zero net change), put a live process back
    /// to its priority class, release a timer period -- and, given a
    /// service, the policy's own pair for it.
    ///
    /// The service pair comes first and in the order `PolicyEngine::plan`
    /// emits it, stop then disable, because the order is what is under test:
    /// reverting backwards must restore the start type before restarting, a
    /// disabled service cannot be started.
    fn build_plan(priority_pid: u32, service: Option<&str>) -> Result<Vec<Mutation>, String> {
        let registry = |name: &str, after: MutationValue| {
            Mutation::new(MutationKind::RegistryValue, scratch::target(name), after)
        };
        let active = PowerAdapter::active_scheme_guid()?;
        let mut plan = Vec::new();
        if let Some(service) = service {
            plan.push(Mutation::new(
                MutationKind::ServiceRunState,
                service,
                MutationValue::from("stopped"),
            ));
            plan.push(Mutation::new(
                MutationKind::ServiceStartType,
                service,
                MutationValue::Dword(SERVICE_DISABLED),
            ));
        }
        plan.extend([
            registry(scratch::EXISTING_DWORD, MutationValue::Dword(1)),
            registry(scratch::EXISTING_TEXT, MutationValue::from("optimized")),
            registry(scratch::ABSENT_VALUE, MutationValue::Dword(1)),
            Mutation::new(
                MutationKind::PowerPlan,
                "active_scheme",
                MutationValue::Str(active),
            ),
            Mutation::new(
                MutationKind::ProcessPriority,
                priority_pid.to_string(),
                MutationValue::from("high"),
            ),
            Mutation::new(
                MutationKind::TimerResolution,
                "system",
                MutationValue::Dword(10_000),
            ),
        ]);
        Ok(plan)
    }

    fn adapters() -> Vec<Box<dyn MutationAdapter>> {
        vec![
            Box::new(ServiceRunStateAdapter),
            Box::new(ServiceStartTypeAdapter),
            Box::new(RegistryAdapter),
            Box::new(PowerAdapter),
            Box::new(ProcessAdapter),
            Box::new(TimerAdapter::default()),
        ]
    }

    // -----------------------------------------------------------------------
    // Modes
    // -----------------------------------------------------------------------

    #[derive(Debug, Default)]
    struct Options {
        mode: String,
        journal: Option<PathBuf>,
        session: String,
        pid: u32,
        kill_at: u32,
        service: Option<String>,
    }

    fn parse(args: &[String]) -> Result<Options, String> {
        let mut options = Options {
            session: zerphyx_crashtest::SESSION_ID.to_owned(),
            ..Options::default()
        };
        let mut iter = args.iter();
        while let Some(flag) = iter.next() {
            let mut value = || iter.next().ok_or_else(|| format!("{flag} needs a value"));
            match flag.as_str() {
                "--mode" => options.mode.clone_from(value()?),
                "--journal" => options.journal = Some(PathBuf::from(value()?)),
                "--session" => options.session.clone_from(value()?),
                "--pid" => options.pid = value()?.parse().map_err(|e| format!("--pid: {e}"))?,
                "--kill-at" => {
                    options.kill_at = value()?.parse().map_err(|e| format!("--kill-at: {e}"))?;
                }
                "--service" => options.service = Some(value()?.clone()),
                other => return Err(format!("unknown argument {other}")),
            }
        }
        if options.mode.is_empty() {
            return Err("--mode is required".to_owned());
        }
        Ok(options)
    }

    fn run(options: &Options, journal: PathBuf) -> i32 {
        let crash = Rc::new(CrashInjector {
            kill_at: options.kill_at,
            count: Cell::new(0),
        });
        let mut registry = AdapterRegistry::new();
        for adapter in adapters() {
            registry.register(Box::new(CrashingAdapter {
                inner: adapter,
                crash: Rc::clone(&crash),
            }));
        }
        let plan = match build_plan(options.pid, options.service.as_deref()) {
            Ok(plan) => plan,
            Err(reason) => {
                eprintln!("cannot build the plan: {reason}");
                return 70;
            }
        };

        let (log, clock) = (StderrLog, FixedClock(options.session.clone()));
        let outcome = Transaction::new(
            registry,
            Box::new(CrashingJournal {
                inner: FileJournal::new(journal),
                crash: Rc::clone(&crash),
            }),
            &log,
            &clock,
        )
        .run(plan, "competitive");

        // Only reached when not killed. The count tells the driver how many
        // iterations the sweep needs.
        println!("boundaries={}", crash.count.get());
        println!("success={}", u8::from(outcome.success));
        if outcome.success { 0 } else { 2 }
    }

    fn recover(options: &Options, journal: PathBuf) -> i32 {
        let mut registry = AdapterRegistry::new();
        for adapter in adapters() {
            registry.register(adapter);
        }
        let (log, clock) = (StderrLog, FixedClock(options.session.clone()));
        let mut transaction =
            Transaction::new(registry, Box::new(FileJournal::new(journal)), &log, &clock);
        let guard = GateGuard {
            service: options.service.clone(),
        };
        let report = RecoveryManager::new(&guard, &log).recover_if_needed(&mut transaction);

        println!("found={}", report.sessions_found);
        println!("recovered={}", report.sessions_recovered);
        println!("failed={}", report.sessions_failed);
        for result in &report.results {
            eprintln!("  {result}");
        }
        if report.clean() { 0 } else { 3 }
    }

    pub fn main() -> i32 {
        let args: Vec<String> = std::env::args().skip(1).collect();
        let options = match parse(&args) {
            Ok(options) => options,
            Err(reason) => {
                eprintln!(
                    "{reason}\nusage: zerphyx-crash-harness --mode <run|recover|sleep|service> \
                     [--journal DIR] [--session ID] [--pid PID] [--kill-at N] [--service NAME]"
                );
                return 64;
            }
        };

        if options.mode == "sleep" {
            // Bounded, so a leaked sleeper cannot outlive the run for long.
            std::thread::sleep(Duration::from_secs(600));
            return 0;
        }
        if options.mode == "service" {
            return service_host::run();
        }

        let Some(journal) = options.journal.clone() else {
            eprintln!("--journal is required for mode {}", options.mode);
            return 64;
        };
        match options.mode.as_str() {
            "run" => run(&options, journal),
            "recover" => recover(&options, journal),
            other => {
                eprintln!("unknown mode {other}");
                64
            }
        }
    }

    /// The throwaway service's body: report running, stop when told to.
    ///
    /// Raw SCM calls rather than `windows-service` (the plan for the real
    /// R3 dispatcher), so the gate adds no dependency. The SCM runs
    /// `service_main` on a thread of its own and `control` on the dispatcher
    /// thread; they share only the status handle and the stop flag.
    mod service_host {
        use std::ffi::c_void;
        use std::sync::atomic::{AtomicPtr, Ordering};
        use std::sync::{Condvar, Mutex};
        use std::time::Duration;

        use windows::Win32::Foundation::{ERROR_CALL_NOT_IMPLEMENTED, NO_ERROR};
        use windows::Win32::System::Services::{
            RegisterServiceCtrlHandlerExW, SERVICE_ACCEPT_STOP, SERVICE_CONTROL_INTERROGATE,
            SERVICE_CONTROL_STOP, SERVICE_RUNNING, SERVICE_STATUS, SERVICE_STATUS_CURRENT_STATE,
            SERVICE_STATUS_HANDLE, SERVICE_STOP_PENDING, SERVICE_STOPPED, SERVICE_TABLE_ENTRYW,
            SERVICE_WIN32_OWN_PROCESS, SetServiceStatus, StartServiceCtrlDispatcherW,
        };
        use windows::core::{PWSTR, w};

        static STATUS: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
        static STOP_REQUESTED: Mutex<bool> = Mutex::new(false);
        static STOP: Condvar = Condvar::new();

        /// A leaked service (a gate killed before its cleanup) stops itself.
        const MAX_LIFETIME: Duration = Duration::from_secs(900);

        fn report(state: SERVICE_STATUS_CURRENT_STATE) {
            let status = SERVICE_STATUS {
                dwServiceType: SERVICE_WIN32_OWN_PROCESS,
                dwCurrentState: state,
                dwControlsAccepted: if state == SERVICE_RUNNING {
                    SERVICE_ACCEPT_STOP
                } else {
                    0
                },
                dwWaitHint: 5_000,
                ..SERVICE_STATUS::default()
            };
            let handle = SERVICE_STATUS_HANDLE(STATUS.load(Ordering::Acquire));
            // SAFETY: the handle came from RegisterServiceCtrlHandlerExW and
            // is never closed; `status` is a valid SERVICE_STATUS.
            let _ = unsafe { SetServiceStatus(handle, &raw const status) };
        }

        unsafe extern "system" fn control(
            control: u32,
            _event: u32,
            _data: *mut c_void,
            _context: *mut c_void,
        ) -> u32 {
            match control {
                SERVICE_CONTROL_STOP => {
                    report(SERVICE_STOP_PENDING);
                    if let Ok(mut requested) = STOP_REQUESTED.lock() {
                        *requested = true;
                    }
                    STOP.notify_all();
                    NO_ERROR.0
                }
                SERVICE_CONTROL_INTERROGATE => NO_ERROR.0,
                _ => ERROR_CALL_NOT_IMPLEMENTED.0,
            }
        }

        unsafe extern "system" fn service_main(_argc: u32, _argv: *mut PWSTR) {
            // The name is not checked for an own-process service.
            // SAFETY: `control` matches LPHANDLER_FUNCTION_EX and lives for
            // the whole process; no context pointer is used.
            let Ok(handle) =
                (unsafe { RegisterServiceCtrlHandlerExW(w!(""), Some(control), None) })
            else {
                return;
            };
            STATUS.store(handle.0, Ordering::Release);
            report(SERVICE_RUNNING);

            if let Ok(requested) = STOP_REQUESTED.lock() {
                let _ = STOP.wait_timeout_while(requested, MAX_LIFETIME, |stop| !*stop);
            }
            report(SERVICE_STOPPED);
        }

        pub fn run() -> i32 {
            // Ignored for an own-process service, but must not be null.
            let mut name = [0_u16; 1];
            let table = [
                SERVICE_TABLE_ENTRYW {
                    lpServiceName: PWSTR(name.as_mut_ptr()),
                    lpServiceProc: Some(service_main),
                },
                SERVICE_TABLE_ENTRYW::default(),
            ];
            // SAFETY: a null-terminated table whose name buffer outlives the
            // call, which returns only once the service has stopped.
            match unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) } {
                Ok(()) => 0,
                Err(error) => {
                    eprintln!("not started by the SCM: {error}");
                    71
                }
            }
        }
    }
}
