# Migration: Python/PyQt6 → Rust

Path from the v1 codebase to the architecture in `ARCHITECTURE.md`.
The reasoning behind the choices below is in `docs/ESTUDO_MIGRACAO_RUST.md`.

## Ground truth

The repository holds two implementations at different stages:

| Code | LOC | Status | Fate |
|---|---|---|---|
| v1 — Python / PyQt6 (`domain/`, `application/`, `infrastructure/`, `ui/`) | ≈ 6,000 + 2,400 tests | **Shipping today** | Stays shippable until cutover; behavioral reference for what the user sees |
| v2 — C++20 (`src/core`, `src/platform`, `tests/*.cpp`) | ≈ 4,400 + 3,200 tests | Phases 0–1 done, phase 2 mostly done | Ported to Rust and **removed** in R2; kept at git tag `cpp-reference` |
| `policy/policy.toml` | — | Canonical | Consumed by v1 and by Rust, unchanged |

The decision recorded here: **port the v2 design, not the v1 code.** v1 has
the three structural defects listed in `ARCHITECTURE.md`, plus the bugs found
during the study (privilege escalation through recovery, `sc.exe` text parsing
that fails on non-English Windows, PID reuse in priority recovery, discarded
results during profile transitions). The C++ code already fixed the design and
carries regression tests for lessons that were expensive to learn; those tests
are the specification for the Rust tests.

## Strategy

Not a big bang. Order is by *risk* — the riskiest, least reversible part
(the transactional engine) is built and proven first, against fakes, before a
single Win32 call is written.

v1 stays runnable and shippable until phase R5 completes. The C++ tree stayed
in the repository, built and tested in CI, until the Rust tiers that replace
it were green; it was then deleted in one change during R2 (git tag
`cpp-reference` keeps it).

## Decisions

| Topic | Decision |
|---|---|
| Language | Rust stable, Cargo workspace |
| Existing C++ | Port to Rust, delete after parity |
| UI | Slint + `tray-icon` |
| Installer | WiX (MSI) |
| Documentation language | English (as before); the study document is in Portuguese |
| Policy changes from `docs/POLICY_AUDIT.md` | Still deferred — parity first, policy changes as a separate, explicit change |

---

## History — the C++ phases

These phases were completed in C++ before the switch to Rust. Their outputs
carry over: the canonical policy table, the audit, the Python domain cleanup,
and every test written against the C++ core.

- **Phase 0 — Freeze the contract ✅.** Policy extracted to `policy.toml`,
  `OptimizationResult` moved into the domain, `LoggerPort` and
  `SessionStorePort` introduced, provenance audit written
  (`docs/POLICY_AUDIT.md`). 187 Python tests green.
- **Phase 1 — Core + fakes ✅.** C++20 core with no platform dependency:
  `Mutation`, `Transaction`, `PolicyEngine`, `SafetyValidator`, journal codec,
  use cases, fakes with failure injection. The exhaustive journal-failure sweep
  found two real defects in `Transaction` (a discarded `mark(Verified)` result
  and a commit failure that left the system modified); both are fixed and
  regression-guarded.
- **Phase 2 — Journal + platform (mostly done).** File journal with
  `WriteFile` + `FlushFileBuffers` and CRC32C; adapters for power, timer,
  process, service and registry; `resume` and pessimistic recovery; crash
  harness. Not done: ETW watcher, `%ProgramData%` ACL.

---

## Phase R0 — Documentation ✅ (this change)

Convert every document from the C++ target to the Rust target:
`ARCHITECTURE.md`, `MIGRATION.md`, `README.md`, `CONTRIBUTING.md`,
`SECURITY.md`, `docs/DESIGN.md`, `docs/POLICY_AUDIT.md`, and the comments in
`policy/policy.toml`.

New requirements that came out of the study and are now part of the
architecture:

- Recovery validates every journal target against the policy table before
  reverting it.
- A `ProcessPriority` target is PID + executable + creation time, not a PID.
- A game-profile transition is two transactions, never a direct restore/apply.
- The timer-resolution change joins the policy audit as a likely no-op.

**Exit:** no document describes C++ as the target. CI is unchanged.

---

## Phase R1 — Workspace + core + testkit (done)

Pure Rust. **No Win32. No UI. No I/O.**

> **Status (November 2026):** core and testkit implemented. 85 tests green
> locally on Windows with the hardening flags (`cargo test --workspace`),
> `cargo fmt --check` and `cargo clippy --all-targets -D warnings` clean.
> Every C++ unit test is ported (61 test cases → 65 Rust tests, as some C++
> `SECTION`s became separate tests), plus 20 new ones: the recovery policy
> guard, `can_produce`, the compiled-in protected set and its agreement with
> `policy.toml`, rollback journal failures being logged, and 3 `proptest`
> properties for the codec.
>
> **Still open:** the Linux CI job has not run yet (no Linux toolchain on the
> development machine); `deny.toml` and the `cargo deny` job are not added
> (`cargo-deny` is not installed locally). The C++ ↔ Rust journal
> cross-check was done in R2, before the C++ tree was removed: see
> `crates/zerphyx-core/tests/cpp_journals.rs`.
>
> Deliberate differences from the C++ core, each covered by a test:
>
> - Recovery reverts only targets the policy can produce
>   (`PolicyEngine::can_produce`), and activation refuses to apply anything
>   recovery would refuse to revert.
> - The compiled-in `PROTECTED_SERVICES` are always part of the critical set,
>   whatever the policy file says.
> - The codec rejects an unknown value tag (C++ read it as `Absent`, turning
>   "restore" into "delete") and non-UTF-8 strings.
> - Journal writes that C++ discarded during rollback are logged.
> - A complete recovery closes the journal as `Recovered` (C++: `Restored`),
>   and a session only counts as recovered if that commit succeeds.
> - Game-name lookup is case-insensitive, as in v1.
>
> Not in R1 (needs the platform layer, R2): process identity in
> `ProcessPriority` targets (PID + executable + creation time).

- Cargo workspace, `rust-toolchain.toml`, workspace lints, `.cargo/config.toml`
  hardening flags, `deny.toml`
- `zerphyx-core`: entities, ports as traits, `PolicyEngine`, `SafetyValidator`,
  `JournalCodec` (byte-compatible with the C++ codec), `Transaction` with all
  six phases and both rollback scopes, the use cases, `RecoveryManager`
- `zerphyx-testkit`: in-memory implementation of every port, including a
  journal that can be told to fail at record *N*
- Port every Catch2 test in `tests/unit/` to `#[test]`; add `proptest` for the
  codec
- CI: new jobs `rust-core-linux` and `rust-windows` running `fmt`, `clippy`
  and `cargo test`, `deny`, and a check that `zerphyx-core` has an empty
  `[dependencies]` table and keeps `#![forbid(unsafe_code)]`

A useful cross-check during this phase: a journal written by the C++ codec
decodes identically in Rust, and vice versa.

**Exit:** the Rust unit suite covers everything the C++ unit suite covers and
is green on Windows and Linux. The C++ core was **not** removed in R1: the
C++ platform adapters and crash harness linked against it and stayed the
reference for R2. The whole C++ tree was removed during R2 (see below).

---

## Phase R2 — Journal + platform (done)

Real disk, real Win32, built on the `windows` and `windows-service` crates.

> **Status (November 2026):** `zerphyx-platform` created (`windows` 0.62).
> Done: `file_journal.rs`, `power_adapter.rs`, `timer_adapter.rs`,
> `process_adapter.rs`, `service_adapter.rs`, `privilege_adapter.rs`,
> `registry_adapter.rs`, `win32_util.rs` -- every adapter -- and
> `policy_loader.rs`, plus the crash gate in `zerphyx-crashtest`. 91 tests
> in the platform crate, all green locally with the hardening flags (177 in
> the workspace with the gate), clippy clean: every C++ journal,
> service and adapter test
> (`test_adapters.cpp` in full), and an end-to-end tier where the core's
> `Transaction` and `RecoveryManager` run on the real disk journal (a
> session cut by a dead process is restored from disk alone and the next
> start finds nothing to do). They change nothing on the machine: the
> journal uses a temp directory, the power test re-applies the active
> scheme, the timer tests release what they take, and priority tests act
> on a child process they spawn and kill. Service tests are read-only
> against `EventLog`, as in C++. Registry tests write only under a
> per-test `HKCU\Software\ZerphyxTest\<pid>-<n>` key (the C++ suite shared
> one key, which the parallel Rust runner would race on), deleted after.
>
> The mutating service tests sit behind `--features platform-tests` and
> need an elevated shell: they create a throwaway demand-start service,
> round-trip its start type, check that stopping a stopped service is a
> no-op, and delete it. Without elevation they fail on their gate rather
> than pass vacuously. The development shell is not elevated, so they run
> in CI instead: the GitHub Windows runner is elevated and discarded after
> each job -- the "VM snapshot" they were written for -- and the Windows
> job runs them as a separate step. Before their first run, a review found
> that both used the same service name while running in parallel (one
> test's setup would have deleted the other's service); each now gets its
> own. Stopping and starting a real service process stays with the crash
> tier.
>
> `policy_loader.rs` (`serde` + `toml`) is the one module of the crate
> that needs no Win32, so it builds on every OS and the Linux job loads
> the real `policy.toml` through it -- not yet verified, as the Linux
> target is not installed on the development machine. Its tests load the
> canonical file, check every field's type (`0xFFFFFFFF` arrives as
> `u32::MAX`, the audit's 4 no-ops and 1 undocumented tweak survive), and
> feed it to `PolicyEngine` and `SafetyValidator`: a full plan from the
> real policy passes both and `can_produce` accepts every mutation in it.
> Like v1 it fails closed; beyond v1 it also refuses unknown fields (a
> typo such as `per_adaptor` would otherwise be ignored), a `value` that
> does not match its `value_type` or does not fit a DWORD, `per_adapter`
> disagreeing with the `{adapter_guid}` placeholder, an unknown hive, a
> `|` in a key or value name, a malformed power GUID, a service listed as
> both critical and tunable, and empty names.
>
> The service adapters use the `windows` crate's SCM bindings, not
> `windows-service`: its `change_config` writes a whole configuration,
> and the adapter must change the start type only (`SERVICE_NO_CHANGE`
> elsewhere). `windows-service` remains the plan for the R3 dispatcher.
>
> Process identity is implemented in the adapter, with no core change:
> the core still binds a bare PID, and `ProcessAdapter::capture` rewrites
> the target to `"<pid>|<executable>|<creation FILETIME>"` before
> `append_all` journals it. Apply, verify and revert open the process once,
> check all three parts on that handle and act through it; a mismatch is
> treated as "process gone" and nothing is touched.
>
> The crate is the only one that lifts `unsafe_code = "forbid"`; it copies
> the workspace lint table (Cargo cannot override a single workspace lint)
> and adds `clippy::undocumented_unsafe_blocks = "deny"` and
> `unsafe_op_in_unsafe_fn = "deny"`. On non-Windows targets it compiles to
> an empty crate, so the Linux job still runs `cargo test --workspace`.
>
> Deliberate differences from the C++ platform layer:
>
> - The timer adapter keeps the C++ choice of `timeBeginPeriod` /
>   `timeEndPeriod` over the undocumented `NtSetTimerResolution` that an
>   earlier draft of this plan named (see the module comment and `docs/POLICY_AUDIT.md`).
> - Applying a timer period while one is already held releases the older
>   request; C++ leaked it until the process exited.
> - `PowerAdapter::active_scheme_guid` / `set_active_scheme` return the
>   Win32 error text instead of an empty string / `false`.
> - `resume` flushes the truncation before reporting success.
> - Power API calls are serialized by a process-wide lock: concurrent
>   first calls into powrprof intermittently fail with
>   `RPC_S_INVALID_BINDING` (reproduced by the parallel test runner).
> - The process adapter accepts an empty target (no game running) in
>   `capture` and `revert`. The transaction passes it through capture
>   before skipping it at apply, so the C++ adapter's "invalid PID" failure
>   would have aborted every activation made with no game open; the
>   in-memory fakes hid it.
> - A bare PID is refused by `apply` and `revert`: without the identity a
>   reused PID cannot be told apart, so the rollback is reported incomplete
>   instead of touching an unknown process.
> - Realtime is unreachable by name, by raw `after` value (C++ accepted any
>   DWORD) and by a journal's `before`.
> - The start-type adapter accepts only auto, demand and disabled (2, 3,
>   4), for apply and for restore. C++ turned any value it could not read
>   into `SERVICE_DISABLED`, so a malformed mutation disabled the service,
>   and accepted boot/system start (driver-only) as well.
> - A service stop or start that times out reports the state it was left
>   in.
> - Elevation is the core's `Privilege` port (`PrivilegeAdapter`) instead
>   of a free function, and fails closed.
> - The registry adapter reads and writes only `REG_DWORD` and `REG_SZ`.
>   C++ captured `REG_EXPAND_SZ` as a plain string and restored it as
>   `REG_SZ`, silently changing the value's type on rollback; any other
>   type is now a capture failure, which aborts before anything is written.
> - Registry targets are parsed strictly: exactly one `|`, no empty or
>   doubled key segments, no NUL, and no unexpanded `{adapter_guid}`
>   placeholder (C++ would have created that key literally).
> - `REG_SZ` data is read up to its first NUL whether or not it is
>   terminated on disk, a `REG_DWORD` of the wrong size is refused, and a
>   value that changes size during the read is retried.
>
> Known limitation, kept from C++: reverting a value whose key `apply`
> had to create deletes the value but leaves the now-empty key. A
> `Mutation` records whether the *value* existed, not the key; fixing it
> needs a journal format change and is deferred.
>
> **Crash gate (the exit criterion below) -- passing.** `zerphyx-crashtest`
> ports `tests/crash/`: a harness binary that runs a real transaction
> through `FileJournal` and the real adapters, ticking a counter before
> and after every journal write and every apply/revert, and calls
> `TerminateProcess` on itself at tick N; and a driver test that kills it
> at every one of the 42 boundaries, runs recovery in a fresh process,
> compares the live state (read with raw Win32, not through the adapters)
> with the baseline -- or with the optimized state when the journal on
> disk holds a `Committed` record -- and then checks that a second
> recovery finds nothing to do and moves nothing. It needs no
> administrator rights and runs in the Windows CI job (about 40 s).
>
> The plan covers registry (restore a DWORD, restore a string, delete a
> value that did not exist), process priority on a separate long-lived
> process, the power scheme (re-applying the active one: zero net change)
> and the timer -- every adapter that can run unelevated (services: see
> below); C++ covered registry and priority. Recovery runs with a guard
> that permits exactly the gate's targets, not a permit-all.
>
> The gate was checked against deliberate breakage, each reverted
> afterwards: a registry adapter that skips deleting a value that did not
> exist fails at boundary 14 (the adapter even logged success -- only the
> independent probe saw the value still there), and optimistic recovery
> (`is_applied` instead of `may_be_live`) fails at boundary 6, the window
> where the C++ gate first found that defect.
>
> **C++ tree removed.** Before deleting it, the C++ tree was built one last
> time with MSVC and its whole suite passed (98/98: 61 unit, 36 platform,
> the crash gate). Then the R1 journal cross-check was done: the C++ codec
> wrote five journals (committed, crashed, recovered, torn, empty --
> every mutation kind, every value tag, absent vs empty, non-ASCII text, a
> negative timestamp, `u32::MAX`, a sequence continued after resume).
> Rust decodes each exactly as the C++ decoder rendered it, Rust re-encodes
> each byte for byte, and the C++ decoder read the Rust-written files
> identically. The files and the C++ renderings are kept as golden
> fixtures (`crates/zerphyx-core/tests/cpp_journals.rs`), so the format
> stays pinned without the C++ code. `src/`, `tests/*.cpp`, the CMake
> files and the two C++ CI jobs (plus the two C++ architecture steps)
> were then removed; the last commit containing them is tagged
> `cpp-reference`. Comments in the Rust tests that say "port of
> `tests/...cpp`" refer to that tag.
>
> **CI.** Every GitHub Actions run until 2026-11-28 ended in
> `startup_failure` with no jobs -- the account was billing-locked -- so
> CI had never executed. The first real run passed Linux (the first
> portability check), architecture, v1-python and, on Windows, everything
> except four process-priority tests that assumed a `NORMAL` baseline (the
> runner runs tests below normal and children inherit it); fixed in
> PR #7, after which all four jobs passed.
>
> **Game detection (`process_watcher/`).** Replaces v1's WMI watcher
> behind a new core port, `ProcessWatcher` / `ProcessEvent`:
>
> - `EtwWatcher` -- a real-time session on `Microsoft-Windows-Kernel-Process`
>   (events 1 and 2, process keyword only), called directly through the
>   `windows` crate. `ferrisetw` was dropped: it would have added a second
>   `windows` version plus `rand`, `time`, `serde` and others to the
>   LocalSystem service. Only `ProcessID` is read from each event, through
>   TDH by name, so nothing depends on the event layout; the name comes
>   from the process (falling back to the event's `ImageName`). A session
>   left behind under the same name by a crashed service is stopped and
>   recreated.
> - `PollingWatcher` -- Toolhelp snapshots every second (v1's latency).
> - `AutoWatcher` -- ETW, falling back to polling when ETW cannot start
>   or is lost mid-run, reporting `BackendChanged`; `Lost` only if polling
>   fails too. This closes the "ETW provider contention" risk below.
>
> v1 parity: a game already running when the watcher starts is not
> reported as started, but its exit is. Tests watch uniquely named copies
> of `PING.EXE`. ETW needs administrator rights: unelevated, the tests
> check that ETW is refused and the fallback works; the real ETW tests
> (detection, replacing a leftover session, losing the session mid-run)
> run only elevated. CI sets `ZERPHYX_EXPECT_ELEVATED=1` on the Windows
> job, which makes "not elevated" a failure, so they cannot pass there by
> being skipped. The development shell is not elevated, so their first
> execution was CI (PR #8), where all of them passed; the elevated
> service tests likewise passed on their first CI run (PR #9).
>
> **Data directory ACL (`data_directory.rs`).** `prepare_data_directory`
> creates `%ProgramData%\Zerphyx` and `journal`, makes `Administrators`
> the owner of both and applies a protected DACL --
> `SYSTEM` and `Administrators` full control, `Users` read and list,
> inherited by everything created inside (SECURITY.md). Any user can
> create folders in `%ProgramData%`, which shapes the code:
>
> - Squatting: whoever creates the folder first owns it and could undo
>   the DACL, so securing also takes ownership for `Administrators`.
>   Unelevated, that fails loudly instead of leaving the folder as it was.
> - Junctions: a junction at `Zerphyx` would make a path-based
>   `SetNamedSecurityInfoW` rewrite the *target's* ACL. The folder is
>   opened with `FILE_FLAG_OPEN_REPARSE_POINT`, refused if it is a reparse
>   point, and secured through that handle, so nothing can be swapped
>   between the check and the change. A test plants a junction and checks
>   the target is untouched; with the flag removed it fails (checked).
>
> Unelevated, the tests apply the DACL to a temp folder and check that a
> standard user can no longer write there but can still list it; the
> elevated test (CI) checks ownership, the DACL on both folders and that
> children inherit exactly the three entries. The service calls this at
> start (R3) and the installer at install (R5); `FileJournal` does not,
> since its tests use temp folders.
>
> **Services in the gate.** With `--features platform-tests` the gate
> registers the crash harness itself as a throwaway service
> (`--mode service`: a minimal SCM dispatcher that reports running and
> stops on request, running as `LocalService`) and puts the policy's own
> pair for it at the front of the plan, in `PolicyEngine::plan`'s order:
> stop, then disable. Every boundary is then swept with the service in the
> probe (state and start type, read with raw SCM calls, not the adapters)
> -- so a crash after the disable but before its journal mark must still
> be undone as "restore demand start, then restart", the only order in
> which a disabled service can come back. It is the same test as the
> unelevated gate, not a second one beside it: both mutate the same HKCU
> key and sleeper. Unelevated the feature build fails on its elevation
> check; the CI runner runs it (step "Crash gate with a real service").
>
> **R2 exit criterion met.** The service sweep passed on its first run
> (PR #11, elevated CI step, about 8 s): every boundary, every adapter.

- `file_journal.rs`: the `.zjl` format on disk, `create_new`,
  `FILE_FLAG_WRITE_THROUGH`, `sync_all` after every record, truncate-at-first-bad-record
  on `resume`
- Adapters in order of blast radius, safest first:
  1. `power_adapter` — `PowerGetActiveScheme` / `PowerSetActiveScheme`
  2. `timer_adapter` — `timeBeginPeriod` / `timeEndPeriod` (documented; not `NtSetTimerResolution`)
  3. `process_adapter` — `SetPriorityClass`, process identity check on revert
  4. `service_adapter` — SCM, no `sc.exe`
  5. `registry_adapter` — last; the only one that writes HKLM
- `policy_loader.rs` — `policy.toml` → `PolicyTable` with `serde` + `toml`
- `process_watcher` replacing the WMI watcher: ETW called directly through the
  `windows` crate (not `ferrisetw`, decided in R2), with a Toolhelp polling
  fallback behind the same trait
- ACL setup for `%ProgramData%\Zerphyx\` (`data_directory.rs`, done)

Each adapter lands with a platform test that applies and reverts for real on
a VM snapshot (port of `tests/platform/*.cpp`).

**Exit criterion — this is the gate for the whole rewrite:**
terminate the harness at every mutation boundary; on restart, recovery
restores state bit-identical to pre-transaction. Automated, every boundary,
every adapter (port of `tests/crash/`). Then the C++ tree is removed entirely
(done: tag `cpp-reference`).

---

## Phase R3 — Service + IPC + CLI (in progress)

- `zerphyx-ipc`: envelope, message enums, frame I/O, client (done)
- `zerphyx_platform::pipe_server`: explicit DACL, first instance,
  `GetNamedPipeClientProcessId` (done); the client's check of the server
  (done, `zerphyx-peer`); `WinVerifyTrust` on the client, pinned to the
  signer's key (done, `zerphyx_peer::verify_client`, docs/SIGNING.md)
- `zerphyxd`: session host, recovery on start, the gate, the pipe loop
  (done, `--console`); the SCM dispatcher (done)
- `zerphyx-cli`: exercises the full command set with no UI (done)

> **Status.** Protocol done (`crates/zerphyx-ipc`, no Win32, tested on
> Linux too): the 12-byte envelope and the message set from
> ARCHITECTURE.md as `serde` enums. Decoding is strict -- unknown
> variants, unknown or missing fields, trailing data, reserved flag bits
> and a length above `MAX_PAYLOAD` (256 KiB, checked from the header
> before the payload is read) are all errors; requests and responses must
> carry a non-zero correlation id and events zero. The crate does not
> depend on `zerphyx-core`: the wire types are its own, so a domain
> refactor cannot change the protocol by accident. One wire sample is
> pinned byte for byte, and proptest feeds random bytes and payloads to
> the decoder. `Request::is_mutating` is the closed list the service will
> use for the interactive-session check. `RunCleanup` / `CleanupReport`
> are left out of version 1 until the cleanup decision (R4) is made;
> adding them is a protocol version bump.
>
> **Pipe done.** The server end is `zerphyx_platform::pipe_server`, not
> `zerphyx-ipc`: it needs Win32 and `unsafe`, and the UI and CLI must not
> depend on anything that can touch the machine. The client
> (`zerphyx_ipc::client`) is plain `std` -- it opens the pipe as a file --
> and stays `unsafe`-free and portable; frame I/O over any `Read` /
> `Write` is `zerphyx_ipc::stream`.
>
> - DACL `D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;0x12018b;;;IU)`, read back from
>   the kernel in a test. The interactive-user mask deliberately leaves out
>   `FILE_CREATE_PIPE_INSTANCE`, which the `GENERIC_WRITE` first planned in
>   ARCHITECTURE.md would have granted: any user could have added its own
>   server instance. A test shows a standard user is refused that, and
>   refused a `GENERIC_WRITE` open. Clients ask for exactly the mask, with
>   identification-level impersonation only.
> - `FILE_FLAG_FIRST_PIPE_INSTANCE` (binding a held name fails with
>   `AddrInUse`), `PIPE_REJECT_REMOTE_CLIENTS`, at most 16 instances, and
>   a waiting instance always holds the name while the listener lives.
> - Overlapped I/O under a blocking API, so the service can write an
>   event while a read waits for the next request (tested: on a
>   synchronous handle that write would block). A pending accept or read
>   can be stopped from another thread.
> - The client sets events aside while waiting for its response, and
>   treats a response to another request, or a request from the service,
>   as a protocol violation. Its tests run against a scripted stream, on
>   Linux too.
>
> Still open on the pipe: the client does not check that the server is
> the service, so a process that takes the name while the service is
> stopped would answer clients (needs Win32, so outside `zerphyx-ipc`);
> and `WinVerifyTrust` on the client, which needs the certificate.
>
> **`zerphyxd` host done, console mode.** `crates/zerphyxd`:
>
> - `host` -- requests onto the use cases, the active session, the
>   selected profile. Start-up undoes crashed transactions, then ends
>   sessions still active (decision below), both under the policy guard,
>   before the pipe is opened. Portable; tested on fakes.
> - `connection` -- per connection: `Hello` first with this protocol
>   version, else the connection closes; mutating requests need a caller
>   in a session other than 0 (read with `ProcessIdToSessionId`).
> - `server` -- the host on one thread (its adapters are not `Send`), a
>   reader and a writer thread per client. Responses and events share the
>   writer's bounded queue, so frames never interleave and a client that
>   stops reading is dropped, not waited on. `GetStatus` is answered from a
>   snapshot (`Busy` while a change runs); a second change is refused with
>   `Busy`, not queued.
> - `main` -- `zerphyxd --console [--policy] [--journal] [--pipe]`, real
>   adapters, refuses to run unelevated. An end-to-end test runs the real
>   binary on the elevated CI runner: a client turns `standard` on and off
>   (the power scheme moves and comes back), then the service is killed
>   with `standard` on and the next start restores the scheme.
>
> Changes in core and platform that came with it: `Journal::load_active`
> lists sessions whose last commit record is `Committed`, and `resume`
> now reopens those as well as crashed ones (anything closed as
> `Restored`, `Recovered` or `Failed` stays closed). Deactivating needed
> this even within one process: the commit that ends an activation closes
> the journal, so the rollback had nowhere to write -- the fake journal
> hid that. `GameProfile::ultra` and `built_in` port v1's `ultra`;
> `custom` waits for a settings store. The selected profile is kept in
> memory only. `GetJournalHistory` answers "not available yet".
>
> **SCM dispatcher done.** `zerphyxd` with no `--console` hands itself to
> the Service Control Manager through `windows-service` (`src/service.rs`;
> `define_windows_service!` keeps the crate free of its own `unsafe`).
> Both modes share `daemon::run`; under the SCM the same flags come from
> the service's `binPath`, and `--log FILE` stands in for the Event Log
> sink until it lands (a service has no stderr).
>
> - `StartPending` while the data directory is secured and recovery runs,
>   `Running` only once the pipe is open, `Stopped` only after the host
>   loop has ended. Stop and pre-shutdown are accepted (pre-shutdown, not
>   shutdown: the SCM waits for a pre-shutdown service, a shutdown handler
>   gets seconds). A failed start reports a service-specific exit code 1.
> - Stopping is `Command::Stop` to the host. A change already running
>   finishes; then `run_host` calls `Host::stop`, which rolls the active
>   session back and closes it in the journal before the loop returns --
>   however the loop ends, the listener failing included. If the rollback
>   cannot reopen the journal, or the machine goes down first, the session
>   stays recorded as active and the next start ends it before the pipe
>   opens. Either way the R3 rule holds: no optimization outlives the
>   service. `--console` keeps no stop path: closing it ends it like a
>   crash, which its end-to-end test relies on.
> - Runs as LocalSystem, image `zerphyxd.exe`, pipe `PIPE_NAME`; the
>   installer registers it as `Zerphyx` (the SCM does not check the name
>   for an own-process service, so tests install it under another).
> - Tests: `Host::stop` on fakes (Linux too); a stop through the real pipe
>   loop on fakes; and with `--features platform-tests`
>   (`tests/service.rs`) the binary installed as a throwaway LocalSystem
>   service, a client turning `standard` on, and an SCM stop that must
>   bring the power scheme back before `Stopped` -- then a second start
>   that must find nothing left to end.
>
> **`zerphyx-cli` done.** `crates/zerphyx-cli`: `status`, `profiles`,
> `select`, `activate [PROFILE]` (default: the selected one),
> `deactivate`, `history [LIMIT]`, `rollback SESSION` -- every request of
> protocol version 1. Exit status 0 done, 1 failed or refused, 2 usage, 3
> a rollback that did not complete. Parsing and every command are tested
> on Linux against a scripted service; arguments are parsed by hand, as in
> zerphyxd, so the planned `clap` is not a dependency.
>
> **The client checks the server** (`crates/zerphyx-peer`), after opening
> the pipe and before `Hello`, so a squatter is sent nothing
> (`zerphyx_ipc::client::open` was split out of `connect` for this). The
> pipe's server PID (`GetNamedPipeServerProcessId`) must be the PID the
> SCM holds for the running `Zerphyx` service, and the SCM must record it
> as `zerphyxd.exe` running as `LocalSystem`. That needs no access to the
> service process (a standard user has none) and only an administrator
> can install or change a service. `--console-service` accepts
> `zerphyxd --console` instead: an elevated `zerphyxd.exe`. `--service
> NAME` names a throwaway test service. The crate only reads; it is the
> second crate allowed `unsafe`, so the CLI and the UI still do not depend
> on `zerphyx-platform`. Tests: the judgement on Linux; on Windows, a pipe
> held by the test process is refused both ways, and the real CLI against
> such a squatter exits 1 with the squatter having received nothing.
>
> **Exit criterion, console mode.** An elevated CI step runs the real
> `zerphyx-cli` against the real `zerphyxd --console`: refused under the
> default check, then `activate standard` moves the power scheme,
> `status` reports it active, a second activation and `activate
> competitive` are refused, and `deactivate` brings the scheme back.
> A second step runs it through zerphyxd installed by the SCM as a
> throwaway LocalSystem service, under the default check (`--service`
> names the test service): `activate standard` and `deactivate` change and
> restore the power scheme, and after an SCM stop the CLI reports the
> service not running, and refuses a squatter that takes its pipe.

By the end of this phase the product is functionally complete and testable
headless. Everything after is presentation.

**Decided (2026-11-28): an optimization never outlives the service.** A
session the journal still holds as active when `zerphyxd` starts -- after
a reboot or a service restart -- is rolled back before the pipe opens, as
v1 did. Each boot starts from the pre-state; the user activates again.

Client verification no longer waits for the certificate: the service pins
signer keys, so a self-signed key generated with `tools/signing` signs
builds now (docs/SIGNING.md). The CA-issued certificate is needed for R5,
so that Windows and SmartScreen name the publisher.

**Exit:** `zerphyx-cli activate standard` (or `ultra`) performs a full
transaction through the service. The built-in profiles are `standard` and
`ultra`, as in v1; "competitive" is the name of the mode
(`ActivateCompetitiveMode`), not of a profile, and stays unknown (decided
2026-12-13). Killing the service mid-transaction still recovers.

---

## Phase R4 — Slint UI

- `theme.slint` — mechanical port of `ui/themes/tokens.py` to a Slint `global`
- Components: `PrimaryButton`, `Card`, `ToggleSwitch`, `StatusBadge`,
  `LogViewer` (`stat_card.py` is empty in v1 — build or drop deliberately)
- Views: home (from `main_window.py`), dashboard (`dashboard.py`),
  cleanup (`limpeza_widget.py`), settings (`settings_widget.py`)
- Tray icon, close-to-tray, `--minimized` start, autostart entry
- `service_client.rs` — async wrapper over the pipe; events become UI updates
- "Made with Slint" attribution in the About view

Decide before this phase ends: the future of the cleanup feature, which is
not reversible and is not a `Mutation`.

**Exit:** visual and functional parity with v1. Launches with no UAC prompt.

---

## Phase R5 — Installer + cutover

- **WiX** MSI replaces Inno Setup (`installer.iss`, `build.bat`)
- Service registration: delayed auto-start, `SERVICE_ERROR_NORMAL`,
  failure actions = restart
- `%ProgramData%\Zerphyx\` created with its ACL by the installer
- **State migration**: existing `%APPDATA%\Zerphyx\state\session_*.json`
  → `%ProgramData%\Zerphyx\`. A session still marked `active` is recovered on
  first service start — after its targets are validated against the policy.
- Authenticode signing on the three executables and the MSI
- Clean-uninstall test: any active optimization is rolled back (custom action
  `zerphyxd --rollback-all`) before the service is removed
- Remove the Python v1 tree, `pyproject.toml`, `requirements*.txt`,
  `pytest.ini`, `build.bat`, `installer.iss` and the `v1-python` CI job

---

## Risks

| Risk | Impact | Mitigation |
|---|---|---|
| **Slint licensing.** The royalty-free desktop license requires visible attribution; the alternatives are GPLv3 or a paid license. | Legal blocker on a commercial release if missed | Attribution in the About view from the first UI commit. Re-check the license terms before R5. |
| **Code-signing certificate.** Windows and SmartScreen show an unknown publisher without it. OV ≈ €209/yr (Certum, cloud key); EV no longer bypasses SmartScreen; identity validation can take weeks. | Blocks R5 (public release); no longer R3, since the service pins a self-signed key | Order before R5; pin its key next to the self-signed one. |
| **ETW provider contention.** Another consumer can hold the kernel process provider. | Game detection silently stops | Done in R2: `AutoWatcher` falls back to Toolhelp polling when ETW cannot start or is lost mid-run, and reports it (`BackendChanged`); tested by stopping the session from outside. |
| **Behavioral drift.** Rust silently diverges from v1/C++ semantics. | Recovery bugs found in production | Shared `policy.toml`, ported test suites, C++-written journals kept as golden files the Rust codec must decode and reproduce byte for byte. |
| **Porting C++ "by feel".** Lessons encoded in C++ comments and tests get lost. | Reintroduced defects (endless recovery replay, optimistic recovery) | Each C++ test is ported before its code is deleted; deletions happen per tier, only after the Rust tier is green. |
| **`unsafe` creep.** Win32 calls spread outside the platform crate. | Memory-safety guarantees lost where they matter most | `unsafe_code = "forbid"` in every other crate; every `unsafe` block carries a `// SAFETY:` comment, enforced by clippy. |
| **Scope creep in R4.** "While we're rewriting the UI, let's redesign it." | Weeks lost, parity never reached | R4 is a **1:1 port**. Redesign is a separate milestone after cutover. |

---

## What is deliberately *not* in scope

- Plugin system (reserved in `ARCHITECTURE.md`, ships ≥ v2.2)
- Telemetry, performance scoring, cloud sync
- Any new optimization tweak, and any change to the existing tweak table

The rewrite changes *how* Zerphyx works, not *what* it does. Adding
features mid-migration destroys the ability to test v2 against v1.
