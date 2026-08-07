# Zerphyx Architecture (v2 — C++20)

> Target architecture for the native rewrite.
> For the phased path from the current Python/PyQt6 codebase, see `MIGRATION.md`.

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
| 1 | Domain imported Infrastructure (`domain/ports/power_port.py` → `infrastructure...settings`), inverting the dependency rule | `zerphyx-core` is a library with **no Win32, no Qt, no I/O**. It cannot compile against platform code. |
| 2 | Rollback state lived in adapter instance fields (`RegistryAdapter._original_values`). A crash left the session file on disk but the recovery path empty. | **Write-ahead journal.** Pre-state is fsync'd to disk *before* the first mutation. |
| 3 | The entire app — including the Qt UI — ran elevated. UAC on every launch, large privileged attack surface, watcher died with the window. | **Privilege split.** A LocalSystem service owns all mutation; the UI runs at medium integrity with no UAC. |

---

# Component Model

Six build targets:

| Target | Kind | Privilege | Depends on |
|---|---|---|---|
| `zerphyx-core` | static lib | — | nothing (freestanding C++20) |
| `zerphyx-platform` | static lib | — | `core` (implements its ports), Win32 |
| `zerphyx-ipc` | static lib | — | nothing |
| `zerphyxd.exe` | Windows Service | LocalSystem | `core`, `platform`, `ipc` |
| `Zerphyx.exe` | Qt 6 client | Medium IL, **no UAC** | `ipc`, Qt6 |
| `zerphyx-cli.exe` | console client | Medium IL | `ipc` |

## Dependency direction

```
                    ┌──────────────┐
   Zerphyx.exe ────►│              │
   (Qt 6, med IL)   │  zerphyx-ipc │◄──── zerphyxd.exe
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

Rules, enforced by the build graph — not by convention:

- `zerphyx-core` links against **no** platform library. A `#include <windows.h>`
  in core is a compile error by construction (it is built with
  `WIN32_LEAN_AND_MEAN` absent and no Win32 SDK in its include path).
- The UI and the service share **only** `zerphyx-ipc`. The UI cannot link
  `zerphyx-platform`, so it physically cannot touch the registry.
- `zerphyx-platform` depends on `core` to implement its ports. Never the reverse.

---

# Project Structure

```
zerphyx/
├── CMakeLists.txt
├── CMakePresets.json
├── vcpkg.json
├── cmake/
│   ├── ZerphyxWarnings.cmake        # /W4 /WX /permissive-
│   ├── ZerphyxHardening.cmake       # /guard:cf /CETCOMPAT /Qspectre /sdl
│   └── CodeSign.cmake               # Authenticode post-build
│
├── src/
│   ├── core/                        # zerphyx-core — no Win32, no Qt
│   │   ├── include/zerphyx/core/
│   │   │   ├── domain/
│   │   │   │   ├── action_result.hpp
│   │   │   │   ├── mutation.hpp             # the transactional unit
│   │   │   │   ├── optimization_session.hpp
│   │   │   │   ├── game_profile.hpp
│   │   │   │   └── safety_rules.hpp
│   │   │   ├── ports/
│   │   │   │   ├── i_power.hpp
│   │   │   │   ├── i_process.hpp
│   │   │   │   ├── i_registry.hpp
│   │   │   │   ├── i_service_control.hpp
│   │   │   │   ├── i_timer.hpp
│   │   │   │   ├── i_privilege.hpp
│   │   │   │   ├── i_journal.hpp             # was: SessionStore
│   │   │   │   ├── i_log_sink.hpp            # was: get_logger()
│   │   │   │   └── i_clock.hpp               # testable time
│   │   │   ├── services/
│   │   │   │   ├── policy_engine.hpp
│   │   │   │   ├── safety_validator.hpp
│   │   │   │   └── transaction.hpp           # the core of v2
│   │   │   └── app/
│   │   │       ├── activate_competitive_mode.hpp
│   │   │       ├── restore_system.hpp
│   │   │       ├── analyze_environment.hpp
│   │   │       └── recovery_manager.hpp
│   │   └── src/
│   │
│   ├── platform/win32/              # zerphyx-platform
│   │   ├── power_adapter.cpp         # PowerSetActiveScheme (no subprocess)
│   │   ├── process_adapter.cpp       # SetPriorityClass, SetProcessInformation
│   │   ├── registry_adapter.cpp      # RegSetValueExW + backup capture
│   │   ├── service_adapter.cpp       # OpenSCManagerW / ChangeServiceConfigW
│   │   ├── timer_adapter.cpp         # NtSetTimerResolution
│   │   ├── privilege_adapter.cpp     # token inspection, SeDebugPrivilege
│   │   ├── etw_process_watcher.cpp   # replaces the WMI polling watcher
│   │   ├── file_journal.cpp          # write-ahead log
│   │   ├── cleanup_adapter.cpp
│   │   └── event_log_sink.cpp        # Windows Event Log + rotating file
│   │
│   ├── ipc/                         # zerphyx-ipc
│   │   ├── protocol.hpp              # versioned envelope + message set
│   │   ├── pipe_server.cpp
│   │   ├── pipe_client.cpp
│   │   └── pipe_security.cpp         # DACL construction, client verification
│   │
│   ├── svc/                         # zerphyxd.exe
│   │   ├── service_main.cpp          # StartServiceCtrlDispatcherW
│   │   ├── dispatcher.cpp            # command → use case
│   │   └── session_host.cpp          # owns the live OptimizationSession
│   │
│   ├── ui/                          # Zerphyx.exe
│   │   ├── main.cpp
│   │   ├── theme/
│   │   │   ├── tokens.hpp             # constexpr port of ui/themes/tokens.py
│   │   │   └── stylesheet.cpp         # QSS generator
│   │   ├── components/                # buttons, cards, toggle, log viewer
│   │   ├── views/                     # dashboard, cleanup, settings
│   │   └── client/service_client.cpp  # async Qt wrapper over zerphyx-ipc
│   │
│   └── cli/                         # zerphyx-cli.exe
│
├── tests/
│   ├── fakes/                       # in-memory implementations of every port
│   ├── unit/                        # Catch2 — runs on any OS, no admin
│   └── platform/                    # requires Windows + admin, VM-gated
│
├── installer/
│   └── zerphyx.wxs                  # WiX: registers the service, sets ACLs
│
└── docs/
```

---

# Layer Responsibilities

## 1. Domain (`zerphyx-core/domain`)

The heart of the system. Pure C++20. No allocation of OS handles, no I/O,
no clock, no randomness — all of it arrives through ports.

### Entities

- `OptimizationSession`
- `Mutation` — see below
- `GameProfile`
- `ActionResult`

### Services

- `PolicyEngine` — turns a `GameProfile` into an ordered `std::vector<Mutation>`
- `SafetyValidator` — hardcoded protection rules
- `Transaction` — the execution engine

### Ports

`IPower`, `IProcess`, `IRegistry`, `IServiceControl`, `ITimer`,
`IPrivilege`, `IJournal`, `ILogSink`, `IClock`.

Every port is an abstract class with a virtual destructor and no Win32
types in its signature. Registry values cross the boundary as a
`RegistryValue` variant (`uint32_t | std::wstring | std::vector<std::wstring>`),
never as `HKEY` or `DWORD`.

The Domain defines *what* must happen — never *how*.

## 2. Application (`zerphyx-core/app`)

Orchestrates use cases and owns transaction boundaries:

- `ActivateCompetitiveMode`
- `RestoreSystem`
- `AnalyzeEnvironment`
- `RecoveryManager`

No Win32 calls. Constructed with port references, so every use case is
unit-testable against fakes with zero mocking framework.

## 3. Platform (`zerphyx-platform`)

Concrete Win32 implementations of the ports. The only layer that includes
`<windows.h>`.

Notable upgrades over v1:

| v1 | v2 |
|---|---|
| `subprocess.run(["powercfg", "/getactivescheme"])` + regex on stdout | `PowerGetActiveScheme` / `PowerSetActiveScheme` |
| WMI `__InstanceOperationEvent WITHIN 1` (≤1s latency, WMI provider CPU cost) | ETW `Microsoft-Windows-Kernel-Process`, events 1/2 (sub-ms, near-zero cost) |
| `winreg` with in-memory backup dict | `RegSetValueExW` with pre-state written to the journal first |
| `timeBeginPeriod` | `NtSetTimerResolution` with the actual achieved resolution reported back |

If Zerphyx is ever ported to another OS, **only this layer changes.**

## 4. UI (`Zerphyx.exe`)

Qt 6.7+ **Widgets** (not QML).

Rationale: v1's UI is already Widgets + a QSS string generated from design
tokens (`assets/styles.qss` is empty — `ui/themes/styles.py` builds it at
runtime). Porting `tokens.py` to a `constexpr` header and `styles.py` to a
QSS generator is close to mechanical. QML would mandate a full visual
rewrite and adds the QML runtime to the distribution for no gain the
current design uses.

Rules:

- No Win32 calls, no registry, no service control
- Cannot link `zerphyx-platform` — enforced by CMake
- Talks only to `zerphyx-ipc`
- Runs at medium integrity; **no UAC prompt on launch**
- All service calls are async; the UI thread never blocks on the pipe

---

# The Transactional Model

## `Mutation` — the single unit of change

Every system change in Zerphyx, without exception, is a `Mutation`:

```cpp
enum class MutationKind : uint16_t {
    PowerPlan = 1,
    RegistryValue = 2,
    ServiceStartType = 3,
    ProcessPriority = 4,
    TimerResolution = 5,
    ServiceRunState = 6,
};

struct Mutation {
    MutationKind          kind;
    std::string           target;          // UTF-8: GUID | "HKLM\\...\\ValueName" | svc | pid
    MutationValue         before;          // captured pre-state
    MutationValue         after;           // intended post-state
    bool                  existed_before;  // distinguishes "restore" from "delete"
    MutationStatus        status;          // Planned|Captured|Applied|Verified|Reverted|Failed
};
```

There is no other way to change the system. A code path that mutates
without producing a `Mutation` cannot be journaled, cannot be rolled back,
and does not ship.

`target` is UTF-8 `std::string`, not `std::wstring`. `wchar_t` is 16-bit on
Windows and 32-bit elsewhere, so a wide string in the domain would quietly
tie the core to one platform's encoding — defeating the Linux build that
proves the core is platform-free. `zerphyx-platform` converts to UTF-16 at
the Win32 boundary; the core never sees a wide string.

## One uniform adapter interface

Every mutation kind is executed through a single contract, rather than five
ports with ad-hoc methods:

```cpp
struct IMutationAdapter {
    virtual MutationKind kind() const = 0;
    virtual ActionResult capture(Mutation&) = 0;      // read-only
    virtual ActionResult apply(const Mutation&) = 0;
    virtual ActionResult verify(const Mutation&) = 0;
    virtual ActionResult revert(const Mutation&) = 0;
};
```

This is what makes `Transaction` generic. In v1 each port had its own
`set_high_performance` / `apply_competitive_tweaks` / `set_high_priority`,
and every caller re-implemented its own capture-apply-rollback sequence — so
rollback logic existed five times, slightly differently each time.

Here it exists once. Adding a new kind of system change means implementing
this interface; journaling, ordering, verification and rollback come for free
and cannot be accidentally skipped.

Read-only queries (`IProcessQuery`, `IPrivilege`) stay separate: they change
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
was introduced, the validator still checked only `ServiceStartType`, so a
plan that *stopped* a critical service would have passed. There is now a
regression test for exactly that.

## `Transaction` — six phases

```
1. plan()      PolicyEngine → ordered vector<Mutation>, `after` filled
2. capture()   each adapter fills `before`. Read-only. Nothing changed yet.
3. persist()   journal.begin() + append(all) + FlushFileBuffers()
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

## Crash recovery

This is what phase 3 buys, and it is the whole reason for the journal.

On service start, `RecoveryManager`:

1. Scans `%ProgramData%\Zerphyx\journal\` for journals without a commit record
2. Validates each record's CRC32C; truncates at the first bad record
3. Reverts every mutation marked `Applied` but not `Reverted`, in reverse order
4. Marks the journal `crashed → recovered`
5. Emits `RecoveryCompleted` to any connected client

Because the service starts at boot, recovery runs even if the user never
opens the UI again. In v1 this could not work: the pre-state only existed
inside a dead process's heap.

**Acceptance test for this subsystem:** `TerminateProcess` on `zerphyxd`
at each of the N mutation boundaries; on restart, system state must be
bit-identical to pre-transaction. This runs in CI on a VM snapshot.

## Journal format

`%ProgramData%\Zerphyx\journal\<session-uuid>.zjl`

```
Header   : "ZRPX" | u16 version | u16 flags | u64 started_unix
           | str session_id | str profile_name
Record*  : u32 payload_len | u16 type | u16 seq | payload | u32 crc32c
Commit   : a record with type == Commit, carrying the final SessionStatus
```

All integers little-endian; `str` is a u32 length followed by UTF-8 bytes.

The session id is a length-prefixed string, not a raw `u128`. The domain
identifies sessions by string (`IClock::new_session_id`), and forcing that
through a 16-byte UUID would mean the journal could only store ids the
domain never promised to produce.

The CRC covers the type, seq and payload — **not** the length prefix. That is
what makes a torn write detectable: a truncated record fails its CRC rather
than being read as valid data of the wrong length.

- Append-only. Written with `WriteFile` + `FlushFileBuffers` — no buffered
  streams, no `std::ofstream`. A buffered stream reports success for bytes
  still sitting in user space, which would make the write-ahead guarantee a
  lie. The handle also carries `FILE_FLAG_WRITE_THROUGH`.
- Opened with `CREATE_NEW`, never `CREATE_ALWAYS`. Silently truncating an
  existing journal would destroy the pre-state of a session that may still
  need rolling back.

### Format vs. durability

The codec (framing, CRC, truncation, corruption handling) lives in
`zerphyx-core` and is platform-free; only the durable write lives in
`zerphyx-platform`.

This split is deliberate. The Win32 durability primitive can only be
exercised on a real machine, but the subtle bugs live in the format — so the
format is tested exhaustively in the unit tier instead, including truncation
at every single byte offset of a complete journal.
- Directory ACL: `SYSTEM:F`, `Administrators:F`, `Users:R`. The UI can read
  history; it cannot forge a journal.
- Retention: last 20 sessions, or 30 days, whichever is larger.

> **Breaking change from v1:** state moves from `%APPDATA%\Zerphyx\state\`
> to `%ProgramData%\Zerphyx\`. `%APPDATA%` is per-user and unreachable from
> a LocalSystem service. The installer migrates existing sessions.

---

# IPC Contract

Transport: named pipe `\\.\pipe\zerphyx-v1`, message mode, overlapped I/O.

## Security

The pipe is the privilege boundary. It is guarded on three levels:

1. **DACL** — built explicitly at creation: `SYSTEM` (FA), `BUILTIN\Administrators`
   (FA), and the interactive user SID (GENERIC_READ | GENERIC_WRITE | FILE_WRITE_ATTRIBUTES).
   Never `NULL` DACL.
2. **Client identity** — on connect the server calls `GetNamedPipeClientProcessId`,
   opens the process, and verifies the image path's Authenticode signature
   chains to the Zerphyx publisher certificate. An arbitrary user process
   cannot issue privileged commands.
3. **Command authorization** — read-only commands (`GetStatus`, `ListProfiles`,
   `GetJournalHistory`) are open to a verified client. Mutating commands
   additionally require the caller to be in an interactive session.

`FILE_FLAG_FIRST_PIPE_INSTANCE` is set to defeat pipe squatting.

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

## Encoding

Binary envelope (`u32 length | u16 type | u16 flags | u32 correlation_id`)
carrying a JSON payload.

JSON is chosen deliberately over protobuf/flatbuffers: traffic is a handful
of messages per second, the payloads are small, and a debuggable wire format
is worth more here than nanoseconds. Encoding is confined to
`zerphyx-ipc/protocol.hpp` — swapping it later touches one file.

`Hello` carries the protocol version. Version mismatch is a hard `Reject`;
the client tells the user to update rather than degrading silently.

---

# Safety Model

`SafetyValidator` enforces, in the domain layer, before any `Mutation`
reaches `capture()`:

Zerphyx must never:

- Disable a service in the critical set (see below)
- Touch anti-cheat components (`vgc`, `vgk`, `EasyAntiCheat`, `BEService`, `faceit`)
- Modify boot configuration (BCD)
- Apply undocumented tweaks
- Run without the privileges a mutation requires — checked up front, not caught mid-apply

Protected service set: `wuauserv`, `WinDefend`, `BFE`, `MpsSvc`, `RpcSs`,
`EventLog`, `Dhcp`, `Dnscache`, `LanmanWorkstation`, `nsi`, plus the
anti-cheat set. Compiled in as `constexpr`; not configurable, not
plugin-overridable.

If safety cannot be guaranteed, the transaction is aborted before phase 3 —
before anything is durable, before anything is applied.

## Tweak provenance

Every entry in the tweak table carries a documentation reference. Under the
project's own "zero undocumented tweaks" rule, each must cite a Microsoft
source or be removed. **`TcpAckFrequency` / `TCPNoDelay` (the Nagle tweak
in `registry_adapter.py`) does not have current Microsoft documentation for
Windows 10/11 and should be re-evaluated or dropped during the port** — v1
applies it today.

---

# Observability

Two sinks, both fed from `ILogSink` in the domain:

- **Windows Event Log** (`Zerphyx` source) — system mutations. Survives
  disk cleanup, visible to IT/support, tamper-evident.
- **Rotating file** `%ProgramData%\Zerphyx\logs\zerphyx.log` — application flow.
  10 MB × 5 files.

Every mutation entry records: timestamp, session id, mutation kind, target,
previous value, new value, result, error. Mutation logging happens through
the journal, so a log line and a journal record can never disagree.

The UI streams `LogLine` events over IPC for the in-app viewer — it does not
read the log file.

No silent failures. Every `ActionResult` with `success == false` reaches
both a sink and the client.

---

# Build & Toolchain

- **CMake** 3.28+, `CMakePresets.json`, Ninja generator
- **MSVC** 19.4x (VS 2022), `/std:c++20 /permissive- /W4 /WX`
- **vcpkg** manifest mode: `qtbase`, `catch2`, `nlohmann-json`
- **Hardening** (all targets): `/guard:cf /CETCOMPAT /DYNAMICBASE
  /HIGHENTROPYVA /NXCOMPAT /Qspectre /sdl`
- **Sanitizers**: `/fsanitize=address` on the debug preset
- **Authenticode**: mandatory on all four executables. Not cosmetic — the
  service's client-verification check depends on it.

## Test strategy

| Tier | Scope | Needs |
|---|---|---|
| `tests/unit` | core domain + application against fakes | nothing; runs on any OS in CI |
| `tests/platform` | each adapter applies and reverts for real | Windows + admin, VM snapshot |
| `tests/crash` | `TerminateProcess` at every mutation boundary | VM snapshot, gated nightly |

The 2,257 lines of existing Python tests are the behavioral specification
for the unit tier — see `MIGRATION.md` phase 1.

---

# Plugin System (deferred)

Plugins were architecturally reserved in v1 and remain unimplemented.

In v2 a plugin is a signed DLL exporting a factory that returns
`IMutationProvider`:

```cpp
struct IMutationProvider {
    virtual std::vector<Mutation> plan(const GameProfile&) = 0;
    virtual ~IMutationProvider() = default;
};
```

Note the shape: a plugin **proposes mutations**. It does not apply them.
The core still validates against `SafetyValidator`, journals, applies, and
rolls back. A plugin therefore cannot bypass the safety model or the
transaction — the worst it can do is propose something that gets rejected.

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
