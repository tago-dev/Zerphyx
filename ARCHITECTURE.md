# Zerphyx Architecture (v2 — Rust)

> Target architecture for the native rewrite.
> For the phased path from the current codebase, see `MIGRATION.md`.
> For the study that led to Rust, see `docs/ESTUDO_MIGRACAO_RUST.md`.

## Philosophy

Zerphyx is a reliability-first system optimizer.

Core principles:

- Deterministic behavior
- Full reversibility, **provable across process death**
- Strict separation of concerns
- Least privilege — the UI never holds the power to mutate the OS
- Zero unsafe tweaks
- System integrity above aggressiveness

Zerphyx does not chase artificial FPS boosts. It enforces a controlled
competitive environment.

---

# Why the rewrite

Three structural defects in v1 motivated this, and each maps to a
decision below.

| # | Defect in v1 | Fix in v2 |
|---|---|---|
| 1 | Domain imported Infrastructure (`domain/ports/power_port.py` → `infrastructure...settings`), inverting the dependency rule | `zerphyx-core` is a crate with **no dependencies at all** — no Win32, no UI, no I/O. It cannot call platform code because it does not declare it in `Cargo.toml`. |
| 2 | Rollback state lived in adapter instance fields (`RegistryAdapter._original_values`). A crash left the session file on disk but the recovery path empty. | **Write-ahead journal.** Pre-state is fsync'd to disk *before* the first mutation. |
| 3 | The entire app — including the Qt UI — ran elevated. UAC on every launch, large privileged attack surface, watcher died with the window. | **Privilege split.** A LocalSystem service owns all mutation; the UI runs at medium integrity with no UAC. |

## Why Rust

The v2 design was first implemented in C++20 (phases 0–2 of the original
plan). It is being ported to Rust for reasons that are specific to this
product, not general language preference:

- **The service is the attack surface.** `zerphyxd` runs as LocalSystem and
  parses input arriving from a named pipe. In C++ a memory-safety bug on that
  path is a local privilege escalation. In safe Rust it is not. `unsafe` is
  confined to `zerphyx-platform`, where every block documents its invariant.
- **Layering enforced by the package manager.** A crate can only use what its
  `Cargo.toml` declares. `zerphyx-core` declares nothing, so a Win32 call in
  the core is a compile error, not a review finding.
- **Errors that cannot be dropped.** The C++ port found a silently discarded
  `mark(Verified)` result in `Transaction`. In Rust an unused `Result` is a
  warning by default and an error under `#![deny(unused_must_use)]`, which
  every crate in this workspace sets.
- **Portability proof for free.** The core is built and tested on Linux in CI
  with the same toolchain and no extra build system.
- **Footprint.** No interpreter, no Qt runtime. The service and CLI are
  single static executables; the UI ships no framework DLLs.

The C++ code was the reference for design and tests during the port. It was
removed once the Rust crash gate passed; it remains available at the git tag
`cpp-reference`. See `MIGRATION.md`.

---

# Component Model

One Cargo workspace, eight crates (plus the crash gate, `zerphyx-crashtest`):

| Crate | Kind | Privilege | Depends on |
|---|---|---|---|
| `zerphyx-core` | library | — | nothing (`#![forbid(unsafe_code)]`) |
| `zerphyx-platform` | library | — | `core` (implements its ports), `windows`, `windows-service` |
| `zerphyx-ipc` | library | — | `serde`, `serde_json` |
| `zerphyx-testkit` | library (dev-only) | — | `core` — in-memory fakes of every port |
| `zerphyxd` | binary — Windows Service | LocalSystem | `core`, `platform`, `ipc` |
| `zerphyx-ui` | binary — `Zerphyx.exe` (Slint) | Medium IL, **no UAC** | `ipc`, `slint`, `tray-icon` |
| `zerphyx-peer` | library | — | `windows` — read-only check that the pipe's server is the service |
| `zerphyx-cli` | binary — console client | Medium IL | `ipc`, `peer` |

## Dependency direction

```
                    ┌──────────────┐
   zerphyx-ui ─────►│              │
   (Slint, med IL)  │  zerphyx-ipc │◄──── zerphyxd
   zerphyx-cli ────►│  (protocol)  │      (LocalSystem)
                    └──────────────┘             │
                                                 ▼
                                     ┌───────────────────────┐
                                     │  application (core)   │
                                     │  use cases, recovery  │
                                     └───────────┬───────────┘
                                                 ▼
                                     ┌───────────────────────┐
                                     │   domain (core)       │◄──── zerphyx-platform
                                     │   entities, ports,    │      (Win32 adapters,
                                     │   Transaction, policy │       implements ports)
                                     └───────────────────────┘
```

Rules, enforced by the crate graph — not by convention:

- `zerphyx-core` has an empty `[dependencies]` table and `#![forbid(unsafe_code)]`.
  It cannot reach Win32, the file system or the clock. CI checks the table
  stays empty, and builds and tests the crate on Linux.
- `zerphyx-ui` and `zerphyx-cli` depend **only** on `zerphyx-ipc` for anything
  touching the service, plus `zerphyx-peer` to check who serves the pipe
  before they send anything. `zerphyx-peer` only reads (the pipe's server
  PID, the SCM's record of the service, a token's elevation). Neither
  declares `zerphyx-platform`, so they physically cannot touch the registry.
- `zerphyx-platform` depends on `core` to implement its traits. Never the reverse.
- `unsafe` is allowed only in `zerphyx-platform`, `zerphyx-peer` (and the
  FFI edges of `zerphyxd`). Every other crate sets `#![forbid(unsafe_code)]`.

---

# Project Structure

```
zerphyx/
├── Cargo.toml                       # [workspace], shared lints and profiles
├── rust-toolchain.toml              # pinned stable toolchain
├── .cargo/config.toml               # hardening flags (see Build & Toolchain)
├── deny.toml                        # cargo-deny: licenses, advisories, bans
├── policy/
│   └── policy.toml                  # canonical policy table
│
├── crates/
│   ├── zerphyx-core/                # no dependencies, no unsafe
│   │   └── src/
│   │       ├── domain/
│   │       │   ├── action_result.rs
│   │       │   ├── mutation.rs              # the transactional unit
│   │       │   ├── optimization_session.rs
│   │       │   ├── game_profile.rs
│   │       │   └── policy_table.rs
│   │       ├── ports/
│   │       │   ├── mutation_adapter.rs      # one trait for every mutation kind
│   │       │   ├── journal.rs               # was: SessionStore
│   │       │   ├── log_sink.rs              # was: get_logger()
│   │       │   └── system_query.rs          # ProcessQuery, Privilege, Clock
│   │       ├── services/
│   │       │   ├── policy_engine.rs
│   │       │   ├── safety_validator.rs
│   │       │   ├── journal_codec.rs         # .zjl format, CRC32C — pure
│   │       │   └── transaction.rs           # the core of v2
│   │       └── app/
│   │           ├── use_cases.rs             # Activate, Restore, Analyze
│   │           └── recovery_manager.rs
│   │
│   ├── zerphyx-platform/            # the only crate that calls Win32
│   │   └── src/
│   │       ├── power_adapter.rs      # PowerGetActiveScheme / PowerSetActiveScheme
│   │       ├── process_adapter.rs    # SetPriorityClass, Toolhelp enumeration
│   │       ├── registry_adapter.rs   # RegSetValueExW + capture
│   │       ├── service_adapter.rs    # SCM via windows-service
│   │       ├── timer_adapter.rs      # timeBeginPeriod (process-scoped, documented)
│   │       ├── privilege_adapter.rs  # token inspection
│   │       ├── process_watcher/      # ETW + Toolhelp polling + fallback; replaces WMI
│   │       ├── file_journal.rs       # write-ahead log on disk
│   │       ├── data_directory.rs     # %ProgramData%\Zerphyx ACL: owner, protected DACL, no junctions
│   │       ├── pipe_server.rs        # the pipe: DACL, first instance, overlapped I/O, client PID
│   │       ├── policy_loader.rs      # policy.toml → PolicyTable
│   │       ├── cleanup_adapter.rs
│   │       └── event_log_sink.rs     # Windows Event Log + rotating file
│   │
│   ├── zerphyx-ipc/
│   │   └── src/
│   │       ├── envelope.rs           # 12-byte header, strict framing
│   │       ├── protocol.rs           # message set
│   │       ├── stream.rs             # frames over any Read / Write
│   │       └── client.rs             # handshake + calls, std only, no unsafe
│   │
│   ├── zerphyx-testkit/              # fakes of every port, failure injection
│   │
│   ├── zerphyxd/                     # zerphyxd.exe
│   │   └── src/
│   │       ├── main.rs               # --console today; SCM dispatcher next
│   │       ├── host.rs               # request → use case, start-up recovery, active session
│   │       ├── connection.rs         # per-connection gate: Hello, interactive caller
│   │       ├── server.rs             # pipe loop: host thread, reader/writer per client
│   │       └── wire.rs               # domain → protocol types
│   │
│   ├── zerphyx-ui/                   # Zerphyx.exe
│   │   ├── ui/
│   │   │   ├── theme.slint           # design tokens (port of ui/themes/tokens.py)
│   │   │   ├── components/           # buttons, cards, toggle, status, log viewer
│   │   │   └── views/                # home, dashboard, cleanup, settings
│   │   └── src/
│   │       ├── main.rs
│   │       ├── tray.rs
│   │       └── service_client.rs     # async wrapper over zerphyx-ipc
│   │
│   ├── zerphyx-peer/                 # clients' read-only check of the pipe's server
│   │
│   ├── zerphyx-cli/                  # zerphyx-cli.exe: every command, no UI
│   │
│   └── zerphyx-crashtest/            # the crash gate: harness bin + driver test
│                                     # (Cargo has no workspace-level tests)
│
├── installer/
│   └── zerphyx.wxs                   # WiX: registers the service, sets ACLs
│
└── docs/
```

---

# Layer Responsibilities

## 1. Domain (`zerphyx-core::domain`)

The heart of the system. Pure Rust. No OS handles, no I/O, no clock, no
randomness — all of it arrives through traits.

### Entities

- `OptimizationSession`
- `Mutation` — see below
- `GameProfile`
- `ActionResult`
- `PolicyTable`

### Services

- `PolicyEngine` — turns a `GameProfile` into an ordered `Vec<Mutation>`
- `SafetyValidator` — compiled-in protection rules
- `JournalCodec` — the `.zjl` wire format, pure
- `Transaction` — the execution engine

### Ports

`MutationAdapter`, `Journal`, `LogSink`, `ProcessQuery`, `Privilege`, `Clock`.

Every port is a trait with no Win32 types in its signature. Values cross the
boundary as `MutationValue`, never as `HKEY` or `DWORD`.

The Domain defines *what* must happen — never *how*.

## 2. Application (`zerphyx-core::app`)

Orchestrates use cases and owns transaction boundaries:

- `ActivateCompetitiveMode`
- `RestoreSystem`
- `AnalyzeEnvironment`
- `RecoveryManager`

No Win32 calls. Constructed with trait objects (`&mut dyn Journal`, …), so
every use case is unit-testable against `zerphyx-testkit` fakes with no
mocking framework.

## 3. Platform (`zerphyx-platform`)

Concrete Win32 implementations of the ports, built on Microsoft's `windows`
crate and `windows-service`. The only crate that contains `unsafe`.

Notable upgrades over v1:

| v1 | v2 |
|---|---|
| `subprocess.run(["powercfg", "/getactivescheme"])` + regex on stdout | `PowerGetActiveScheme` / `PowerSetActiveScheme` |
| `subprocess.run(["sc", ...])` + matching English text in localized output | Service Control Manager API — locale-independent |
| WMI `__InstanceOperationEvent WITHIN 1` (≤1s latency, WMI provider CPU cost) | ETW `Microsoft-Windows-Kernel-Process`, events 1/2 (sub-ms, near-zero cost) |
| `winreg` with in-memory backup dict | `RegSetValueExW` with pre-state written to the journal first |
| `timeBeginPeriod` in the UI process | `timeBeginPeriod` in the service, held and released by a journaled `Mutation` (`NtSetTimerResolution` is undocumented, so it is not used) |

Every Win32 handle is wrapped in a type that implements `Drop`; no raw
`HANDLE` or `HKEY` leaves this crate.

If Zerphyx is ever ported to another OS, **only this crate changes.**

## 4. UI (`zerphyx-ui` → `Zerphyx.exe`)

**Slint**, with the system tray provided by `tray-icon`.

Rationale: v1's look is defined entirely by design tokens
(`ui/themes/tokens.py`) fed into a generated QSS string. Those tokens port
almost mechanically to a Slint `global Theme { ... }`, and Slint's custom
components can reproduce the v1 widgets (neon CTA, toggle switch, cards,
status badge, mono log viewer) without a heavyweight runtime. A web-view UI
would make the CSS port trivial but contradicts the footprint goal; an
immediate-mode UI gives less control over the established visual identity.

Licensing: Slint is used under its royalty-free license for desktop
applications, which requires visible attribution ("Made with Slint", e.g.
in the About view). See `MIGRATION.md` → Risks.

Rules:

- No Win32 mutation calls, no registry, no service control
- Cannot depend on `zerphyx-platform` — enforced by the crate graph
- Talks to the service only through `zerphyx-ipc`
- Runs at medium integrity; **no UAC prompt on launch**
- All service calls are async; the UI thread never blocks on the pipe
- Read-only system metrics for the dashboard (CPU, RAM) are read locally
  with `sysinfo`; they need no privilege and change nothing

---

# The Transactional Model

## `Mutation` — the single unit of change

Every system change in Zerphyx, without exception, is a `Mutation`:

```rust
#[repr(u16)]
pub enum MutationKind {
    PowerPlan = 1,
    RegistryValue = 2,
    ServiceStartType = 3,
    ProcessPriority = 4,
    TimerResolution = 5,
    ServiceRunState = 6,
}

pub enum MutationValue {
    Absent,                 // did not exist before — distinct from ""
    Dword(u32),
    Str(String),
    MultiStr(Vec<String>),
}

pub struct Mutation {
    pub kind: MutationKind,
    pub target: String,          // UTF-8: GUID | "HKLM\\...\\ValueName" | svc | process identity
    pub before: MutationValue,   // captured pre-state
    pub after: MutationValue,    // intended post-state
    pub existed_before: bool,    // distinguishes "restore" from "delete"
    pub status: MutationStatus,  // Planned|Captured|Applied|Verified|Reverted|Failed
}
```

There is no other way to change the system. A code path that mutates
without producing a `Mutation` cannot be journaled, cannot be rolled back,
and does not ship.

`target` is a UTF-8 `String`. `zerphyx-platform` converts to UTF-16 at the
Win32 boundary; the core never sees a wide string, which is part of what
keeps it building on Linux.

### Process identity

A `ProcessPriority` target is not a bare PID. PIDs are reused: after a crash
or a reboot, a PID recorded in a journal may belong to an unrelated process,
and v1's recovery would set that process's priority. The target encodes
`pid`, executable name and process creation time, and `revert` does nothing
unless all three still match.

## One uniform adapter trait

Every mutation kind is executed through a single contract, rather than five
ports with ad-hoc methods:

```rust
pub trait MutationAdapter {
    fn kind(&self) -> MutationKind;
    fn capture(&mut self, m: &mut Mutation) -> ActionResult;  // read-only
    fn apply(&mut self, m: &Mutation) -> ActionResult;
    fn verify(&mut self, m: &Mutation) -> ActionResult;
    fn revert(&mut self, m: &Mutation) -> ActionResult;
}
```

This is what makes `Transaction` generic. In v1 each port had its own
`set_high_performance` / `apply_competitive_tweaks` / `set_high_priority`,
and every caller re-implemented its own capture-apply-rollback sequence — so
rollback logic existed five times, slightly differently each time.

Here it exists once. Adding a new kind of system change means implementing
this trait; journaling, ordering, verification and rollback come for free
and cannot be accidentally skipped.

Read-only queries (`ProcessQuery`, `Privilege`) stay separate: they change
nothing, so they need no journaling, no rollback and no privilege.

### Why services produce two mutations

Disabling a service and stopping it are two changes with two pre-states, so
the policy engine emits `ServiceRunState` then `ServiceStartType` for each.

The tempting shortcut — one mutation carrying a `{start_type, was_running}`
pair — needs a stringly-typed value and, worse, hides a real defect: changing
only the start type leaves a running service running. That is an
"optimization" the UI reports as applied which does nothing until the next
reboot, the same trap `NetworkThrottlingIndex` falls into (see
`docs/POLICY_AUDIT.md`).

Two mutations also make rollback order fall out for free. Reverting walks
backward, giving *restore start type, then restart* — the only sequence that
works, since a service still marked `SERVICE_DISABLED` refuses to start.

Adding a mutation kind carries one obligation that is easy to miss:
`SafetyValidator::validate_plan` must learn about it. When `ServiceRunState`
was introduced in the C++ implementation, the validator still checked only
`ServiceStartType`, so a plan that *stopped* a critical service would have
passed. There is a regression test for exactly that, and it is ported.
In Rust the validator matches on `MutationKind` exhaustively, so a new
variant does not compile until the validator handles it.

### Game profile transitions are transactions

v1 switches between the global profile and a per-game profile by calling
restore and apply methods directly and discarding their results. In v2 a
transition is a `RestoreSystem` of the current session followed by an
`ActivateCompetitiveMode` with the new profile — two journaled transactions,
each with its own rollback.

## `Transaction` — six phases

```
1. plan()      PolicyEngine → ordered Vec<Mutation>, `after` filled
2. capture()   each adapter fills `before`. Read-only. Nothing changed yet.
3. persist()   journal.begin() + append_all() + FlushFileBuffers()
               ◄── POINT OF NO RETURN. Every pre-state is now durable.
4. apply()     execute each mutation; after each, journal.mark(i, Applied) + flush
5. verify()    re-read live state, compare against `after`
6. commit()    journal.commit() — session marked complete
```

Failure at any point in 4 or 5 triggers `rollback()`: walk the journal
backward, revert every mutation marked `Applied`, mark each `Reverted`.

A failure at 6 also rolls back. Reporting failure while leaving the system
modified would break the guarantee: the user is told it failed, but every
mutation stays in place until the next service start replays the uncommitted
journal. Rolling back immediately keeps the promise, and the uncommitted
journal replay then finds everything already `Reverted` and does nothing.

**No partial application is ever left in place.**

### The one survivable journal failure

`mark(Verified)` is the single journal write that may fail without aborting.
The journal stays at `Applied`, so a crash immediately afterward causes
recovery to revert a mutation that was in fact fine — pessimistic, but
correct. Aborting instead would roll back a fully applied and verified
optimization for no safety gain.

It is logged, never silently discarded: a journal that cannot write here will
usually fail to commit too, and that *is* fatal.

Every other journal write failure aborts the transaction.

### Rollback scope

A rollback inside a live transaction knows the true status of every mutation
and reverts only those `Applied` or `Verified` (`RollbackScope::AppliedOnly`).

A rollback driven by a journal read from disk does not: the status mark is
written *after* the change lands, so there is always a window where the
system is modified but the journal still says `Captured`. Recovery therefore
reverts everything not already `Reverted` (`RollbackScope::Pessimistic`).
Reverting a mutation that never landed writes back the value already there;
skipping one that did loses the change forever.

## Crash recovery

This is the whole reason for the journal.

On service start, `RecoveryManager`:

1. Scans `%ProgramData%\Zerphyx\journal\` for journals without a commit record
2. Validates each record's CRC32C; truncates at the first bad record
3. **Validates every target against the policy table** — a journal entry whose
   target is not a registry value, service or power setting that the policy
   can produce is refused, not reverted
4. Reopens the journal (`resume`) and reverts, in reverse order, every
   mutation that may be live
5. Marks the journal `crashed → recovered` with a commit record
6. Then ends every session the journal still holds as active (last commit
   record `Committed`): same guard, same `resume`, closed as `Restored`.
   An optimization never outlives the service — after a reboot or a
   service restart the machine starts from its pre-state, as in v1
   (decided in R3). A deactivation that died half-way is still `Committed`
   on disk, so it is finished here too.
7. Only then opens the pipe, so no client can ask for anything while a
   crashed or left-over transaction may still be on the machine

Step 3 is defense in depth. The directory ACL already prevents a user process
from writing a journal, but recovery runs as LocalSystem and writes `HKLM`:
it must never be a primitive that writes whatever a file says. v1 had exactly
that hole — it restored arbitrary registry values from a user-writable JSON
file while elevated.

Step 4 must reopen the file. Without it, recovery cannot write its marks or
its commit record, the journal is found incomplete on every subsequent start,
and the same session is reverted again forever — stomping any value the user
has since set by hand.

Because the service starts at boot, recovery runs even if the user never
opens the UI again.

**Acceptance test for this subsystem:** terminate `zerphyxd` at each of the N
mutation boundaries; on restart, system state must be bit-identical to
pre-transaction. This runs on a VM snapshot.

## Journal format

`%ProgramData%\Zerphyx\journal\<session-uuid>.zjl`

```
Header   : "ZRPX" | u16 version | u16 flags | u64 started_unix
           | str session_id | str profile_name
Record*  : u32 payload_len | u16 type | u16 seq | payload | u32 crc32c
Commit   : a record with type == Commit, carrying the final SessionStatus
```

All integers little-endian; `str` is a u32 length followed by UTF-8 bytes.
The format is byte-compatible with the C++ implementation it was first written
in: journals produced by the C++ codec are kept as golden files in
`crates/zerphyx-core/tests/fixtures/cpp_journals/`, and the Rust codec must
decode them identically and re-encode them byte for byte.

The session id is a length-prefixed string, not a raw `u128`. The domain
identifies sessions by string (`Clock::new_session_id`), and forcing that
through a 16-byte UUID would mean the journal could only store ids the
domain never promised to produce.

The CRC covers the type, seq and payload — **not** the length prefix. That is
what makes a torn write detectable: a truncated record fails its CRC rather
than being read as valid data of the wrong length.

- Append-only. Written with `std::fs::File` (unbuffered: every `write_all` is
  a `WriteFile`) followed by `File::sync_all()` (`FlushFileBuffers`). Never
  through a `BufWriter`, which reports success for bytes still in user space
  and would make the write-ahead guarantee a lie. The handle is opened with
  `FILE_FLAG_WRITE_THROUGH` via `OpenOptionsExt::custom_flags`.
- Opened with `OpenOptions::create_new(true)` (`CREATE_NEW`), never `create(true)`
  + truncate. Silently truncating an existing journal would destroy the
  pre-state of a session that may still need rolling back.

### Format vs. durability

The codec (framing, CRC, truncation, corruption handling) lives in
`zerphyx-core` and is platform-free; only the durable write lives in
`zerphyx-platform`.

This split is deliberate. Durability can only be exercised on a real machine,
but the subtle bugs live in the format — so the format is tested exhaustively
in the unit tier instead, including truncation at every single byte offset of
a complete journal and property-based corruption with `proptest`.

- Directory ACL: `SYSTEM:F`, `Administrators:F`, `Users:R`. The UI can read
  history; it cannot forge a journal.
- Retention: last 20 sessions, or 30 days, whichever is larger.

> **Breaking change from v1:** state moves from `%APPDATA%\Zerphyx\state\`
> to `%ProgramData%\Zerphyx\`. `%APPDATA%` is per-user and unreachable from
> a LocalSystem service. The installer migrates existing sessions.

---

# IPC Contract

Transport: named pipe `\\.\pipe\zerphyx-v1`, message mode, overlapped I/O
(tokio's Windows named-pipe support on both ends).

## Security

The pipe is the privilege boundary. It is guarded on three levels:

1. **DACL** — built explicitly at creation, protected, never `NULL`:
   `D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;0x12018b;;;IU)`. Interactive users
   (`IU`) get `FILE_GENERIC_READ | FILE_WRITE_DATA | FILE_WRITE_ATTRIBUTES`
   and nothing more. Not `GENERIC_WRITE`: it includes `FILE_APPEND_DATA`,
   which on a pipe is `FILE_CREATE_PIPE_INSTANCE`, and would let any user
   add a server instance beside the service's and answer its clients.
   `IU` rather than the console user's SID, so the DACL does not have to be
   rebuilt on every logon or session switch; level 3 checks the session.
   The pipe also sets `PIPE_REJECT_REMOTE_CLIENTS`.
2. **Client identity** — on connect the server calls `GetNamedPipeClientProcessId`,
   and verifies with `WinVerifyTrust` that the image carries an intact
   Authenticode signature by a **pinned key**: the SHA-256 of the signer's
   public key must be in `crates/zerphyx-peer/trusted-signers.txt` (or a
   `--trust-signer` flag). A self-signed key is accepted only through its
   pin; a CA-trusted signature by any other key is refused. A refused
   client is answered `NotAuthorized` and disconnected before `Hello`. An
   arbitrary user process cannot issue privileged commands. See
   docs/SIGNING.md.
3. **Command authorization** — read-only commands (`GetStatus`, `ListProfiles`,
   `GetJournalHistory`) are open to a verified client. Mutating commands
   additionally require the caller to be in an interactive session.

The first pipe instance is created with `FILE_FLAG_FIRST_PIPE_INSTANCE` to
defeat pipe squatting: if anyone holds the name, the service fails to start
instead of becoming a second instance of their pipe. Clients connect with
identification-level impersonation only, so a process holding the pipe can
learn who connected but never act as them.

Clients check that the server is the service before sending anything
(`zerphyx-peer`). A user process can take the name while the service is
stopped, so the client asks the kernel for the server's PID
(`GetNamedPipeServerProcessId`) and requires it to be the PID the SCM holds
for the running `Zerphyx` service, which the SCM must record as
`zerphyxd.exe` running as `LocalSystem`. Only an administrator can install
or reconfigure a service, and the check needs no access to the service
process, which a standard user does not have. `zerphyxd --console` is
accepted only with `--console-service`, and then must be an elevated
`zerphyxd.exe`. Still open: `WinVerifyTrust` on the server image -- the
same key-pin check as the service's check of its clients, in the other
direction (`zerphyx_peer::verify_file`).

Where the code lives: the server end (`zerphyx_platform::pipe_server`)
needs Win32 and `unsafe`; the client (`zerphyx_ipc::client`) is plain
`std`, so the UI and CLI depend on nothing that can change the machine.

## Message set

```
Requests   Hello(protocol_version)          Responses  Ack / Reject(reason)
           GetStatus                                   Status
           ActivateProfile(name)                       TransactionResult
           Deactivate                                  TransactionResult
           ListProfiles / SetProfile                   ProfileList / Ack
           RunCleanup(targets)                         CleanupReport
           GetJournalHistory(limit)                    JournalSummary[]
           ForceRollback(session_id)                   TransactionResult

Events (server → client, unsolicited)
           StateChanged | GameDetected | GameExited
           MutationApplied | TransactionFailed | RecoveryCompleted | LogLine
```

Requests, responses and events are Rust enums in `zerphyx-ipc::protocol`,
serialized with `serde`. Unknown variants and fields are rejected, not
ignored.

`RunCleanup` / `CleanupReport` are not in protocol version 1: cleanup is
not a `Mutation`, and whether it survives is decided in R4. Adding them
bumps the version.

## Encoding

Binary envelope (`u32 length | u16 type | u16 flags | u32 correlation_id`)
carrying a JSON payload.

JSON is chosen deliberately over protobuf/flatbuffers: traffic is a handful
of messages per second, the payloads are small, and a debuggable wire format
is worth more here than nanoseconds. Encoding is confined to
`zerphyx-ipc::protocol` — swapping it later touches one module.

`Hello` carries the protocol version. Version mismatch is a hard `Reject`;
the client tells the user to update rather than degrading silently.

The service enforces a maximum message length before allocating, and every
payload is deserialized into a typed message before it reaches a use case.

---

# Safety Model

`SafetyValidator` enforces, in the domain layer, before any `Mutation`
reaches `capture()`:

Zerphyx must never:

- Disable or stop a service in the critical set (see below)
- Touch anti-cheat components (`vgc`, `vgk`, `EasyAntiCheat`, `BEService`, `faceit`)
- Modify boot configuration (BCD)
- Apply undocumented tweaks
- Run without the privileges a mutation requires — checked up front, not caught mid-apply

Protected service set: `wuauserv`, `WinDefend`, `BFE`, `MpsSvc`, `RpcSs`,
`EventLog`, `Dhcp`, `Dnscache`, `LanmanWorkstation`, `nsi`, plus the
anti-cheat set. Compiled in as a `const` array; not configurable, not
plugin-overridable. `policy.toml` mirrors it for audit, and a unit test
asserts the two agree.

If safety cannot be guaranteed, the transaction is aborted before phase 3 —
before anything is durable, before anything is applied.

## Tweak provenance

Every entry in the tweak table carries a documentation reference. Under the
project's own "zero undocumented tweaks" rule, each must cite a Microsoft
source or be removed. The audit in `docs/POLICY_AUDIT.md` found four verified
no-ops, one tweak that requires a reboot, and one undocumented tweak
(`TCPNoDelay` at the per-interface path). It also covers the timer
resolution change, which since Windows 10 2004 affects only the calling
process.

Policy changes are deliberately **not** made during the port: behavioral
parity with v1 is the acceptance bar, and changing the table at the same
time would make any difference impossible to attribute.

---

# Observability

Two sinks, both fed from `LogSink` in the domain:

- **Windows Event Log** (`Zerphyx` source) — system mutations. Survives
  disk cleanup, visible to IT/support, tamper-evident.
- **Rotating file** `%ProgramData%\Zerphyx\logs\zerphyx.log` — application flow.
  10 MB × 5 files.

Internally the service uses `tracing`; the two sinks are `tracing` layers.

Every mutation entry records: timestamp, session id, mutation kind, target,
previous value, new value, result, error. Mutation logging happens through
the journal, so a log line and a journal record can never disagree.

The UI streams `LogLine` events over IPC for the in-app viewer — it does not
read the log file.

No silent failures. Every `ActionResult` with `success == false` reaches
both a sink and the client.

---

# Build & Toolchain

- **Rust** stable, pinned in `rust-toolchain.toml`, target
  `x86_64-pc-windows-msvc` (MSVC linker from the VS 2022 Build Tools)
- **Cargo workspace** with shared `[workspace.lints]`:
  `unsafe_code = "forbid"` (overridden only in `zerphyx-platform`),
  `unused_must_use = "deny"`, `clippy::all = "deny"`
- `cargo fmt --check` and `cargo clippy --all-targets -- -D warnings` gate CI
- `cargo deny check` for licenses, advisories and duplicate dependencies
- **Hardening** (`.cargo/config.toml`, all binaries):
  - `-C control-flow-guard` (Control Flow Guard)
  - `-C link-arg=/CETCOMPAT` (shadow stack)
  - `-C target-feature=+crt-static` (no VC++ Redistributable at install)
  - ASLR, high-entropy VA and DEP are on by default for the MSVC target
  - Release profile: `panic = "abort"` in the service is **not** used — a
    panic must unwind to the dispatcher so the active transaction can roll
    back; `overflow-checks = true` is kept in release
- **Authenticode**: mandatory on all three executables and the MSI. Not
  cosmetic — the service's client-verification check depends on it.

## Test strategy

| Tier | Scope | Command | Needs |
|---|---|---|---|
| unit | core domain + application against `zerphyx-testkit` fakes | `cargo test -p zerphyx-core` | nothing; runs on any OS in CI |
| platform | each adapter applies and reverts for real | `cargo test -p zerphyx-platform` (read-only and HKCU / child-process paths); `--features platform-tests` adds the mutating service paths | Windows; the feature needs admin and a VM snapshot |
| crash | terminate at every mutation boundary | `cargo test -p zerphyx-crashtest` | Windows, no admin (HKCU, a temp dir, a child process); runs in the Windows CI job |

The Rust tiers were ported from the C++ Catch2 suites (unit, platform,
crash; see the `cpp-reference` tag), and the Python v1 suite remains the
behavioral reference — see
`MIGRATION.md`.

---

# Plugin System (deferred)

Plugins were architecturally reserved in v1 and remain unimplemented.

A plugin **proposes mutations**. It does not apply them. The core still
validates against `SafetyValidator`, journals, applies, and rolls back. A
plugin therefore cannot bypass the safety model or the transaction — the
worst it can do is propose something that gets rejected.

Rust has no stable ABI, so a plugin is not a Rust `dyn Trait` across a DLL
boundary. The planned shape is a signed DLL exporting a single `extern "C"`
function that receives a serialized `GameProfile` and returns a serialized
list of proposed mutations, which the service deserializes and validates
like any other untrusted input.

Unsigned plugins do not load. Ships no earlier than v2.2.

---

# Non-Goals

Zerphyx does not:

- Inject into game processes
- Hook memory or install kernel drivers
- Modify anti-cheat behavior
- Promise artificial FPS increases
- Require cloud services to function

Zerphyx is offline-first. The service makes no outbound network connections.

---

# Design Priorities

1. Stability over aggressiveness
2. Reversibility over performance claims
3. Determinism over experimentation
4. Least privilege over convenience
5. Transparency over gimmicks

If a tweak increases risk, it is rejected.

---

# Final Principle

Zerphyx is not a booster. It is a controlled competitive environment manager.

If the system cannot be safely restored — **including after the process is
killed mid-transaction** — the feature does not ship.
