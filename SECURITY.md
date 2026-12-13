## Security Policy

Zerphyx is a reliability-first system optimizer.\
Security, system integrity, and user trust are non-negotiable.

This document defines security boundaries, reporting process, and
operational constraints.

---

## Security Principles

1.  No game process injection
2.  No memory hooking
3.  No anti-cheat interaction
4.  No undocumented system modifications
5.  No boot configuration (BCD) edits
6.  No privilege escalation exploits
7.  Least privilege --- no component holds more authority than its job requires

Zerphyx operates strictly within documented Windows APIs and
administrative permissions explicitly granted by the user at install time.

---

## Operational Boundaries

Zerphyx WILL:

- Modify power plans (reversible)
- Adjust process priority (reversible)
- Control non-critical Windows services (validated against a compiled-in
  protected set)
- Modify specific registry keys (journaled & reversible)
- Install a Windows service, disclosed at install time (see Privilege Model)
- Log all system mutations

Zerphyx WILL NOT:

- Disable Windows Defender
- Modify anti-cheat services
- Inject into game processes
- Install or modify kernel drivers
- Tamper with system boot configuration
- Make outbound network connections

---

## Privilege Model

Zerphyx runs as **two processes at different privilege levels**.

| Component | Privilege | Can mutate the system |
|---|---|---|
| `zerphyxd.exe` | LocalSystem, delayed auto-start | Yes --- exclusively |
| `Zerphyx.exe` (UI) | Medium integrity, **no elevation** | No |

Consequences, and they are deliberate:

- Administrator rights are required **once, at install time.** The UI is
  launched unelevated thereafter and never triggers UAC.
- The UI crate does not depend on the platform crate. It has no code path
  to the registry, the SCM, or power configuration --- this is enforced by
  the Cargo crate graph, not by policy.
- A compromise of the UI process does not yield privileged system access.
  It yields the ability to send messages to a pipe that authenticates and
  authorizes its callers.

### On the background service

Zerphyx **does** install a persistent service, and this is a change from
v1. It is disclosed at install time and is not optional, because it is
what makes the reliability guarantee real: the service starts at boot and
performs crash recovery even if the user never opens the UI again. In v1
the recovery path died with the UI process.

The service is idle when Competitive Mode is inactive. It does not
optimize, mutate, or collect anything without an explicit command.

---

## The IPC Boundary

The named pipe `\\.\pipe\zerphyx-v1` is the privilege boundary and is
therefore the primary security surface. It is defended on three levels:

1.  **DACL** --- constructed explicitly at creation: `SYSTEM` (full),
    `BUILTIN\Administrators` (full), interactive user SID (read/write).
    Never a `NULL` DACL. `FILE_FLAG_FIRST_PIPE_INSTANCE` is set to defeat
    pipe squatting.

2.  **Client identity** --- on connect, the server resolves the caller via
    `GetNamedPipeClientProcessId` and verifies that the client image
    carries an intact Authenticode signature by a key pinned in the
    service (docs/SIGNING.md). An arbitrary user process cannot issue
    privileged commands. A process of the same user can still inject into
    a signed client it started; level 3 and the policy bound what it can
    do.

3.  **Command authorization** --- read-only commands are available to any
    verified client. Mutating commands additionally require the caller to
    be in an interactive session.

All input crossing this boundary is treated as untrusted and validated
against the protocol schema before reaching a use case.

---

## Journal & Rollback Enforcement

All system modifications are:

- Captured before execution
- Written and fsync'd to a write-ahead journal **before the first
  mutation is applied**
- Transactional --- no partial application is left in place
- Fully reversible, including after process termination

If an operation fails:

- Automatic rollback is triggered from the journal
- The session is marked as failed
- Logs and journal are preserved for inspection

If the process is killed mid-transaction, recovery runs at next service
start and reverts every mutation that may have landed, in reverse order.
This is verified by terminating the service at every mutation boundary and
asserting bit-identical restoration.

Recovery runs as LocalSystem and writes `HKLM`, so it never trusts a
journal blindly:

- Journals live in `%ProgramData%\Zerphyx\journal\` with an explicit ACL
  (`SYSTEM` and `Administrators` full control, `Users` read). A user process
  cannot create or alter one.
- Every journal target is validated against the policy table before it is
  reverted. A target the policy cannot produce is refused and logged, not
  reverted. Recovery is never a primitive that writes whatever a file says.
- A process-priority target is matched by PID, executable name and creation
  time, so a reused PID is never touched.

> v1 did not have these protections: it restored registry values and service
> start types, as administrator, from JSON files in `%APPDATA%`, which any
> process of the user can write. This is fixed by design in v2 and recorded
> in `docs/ESTUDO_MIGRACAO_RUST.md`.

System state is never intentionally left inconsistent.

---

## Anti-Cheat Compliance

Zerphyx does not:

- Interact with anti-cheat software
- Hook game processes
- Modify game memory
- Inject DLLs

Game detection uses the ETW `Microsoft-Windows-Kernel-Process` provider ---
a documented, passive, read-only telemetry consumer. Zerphyx observes that
a process started; it does not open, read, or attach to it beyond setting
priority via `SetPriorityClass`.

Anti-cheat services (`vgc`, `vgk`, `EasyAntiCheat`, `BEService`, `faceit`)
are in the compiled-in protected set and cannot be modified by any code
path, including plugins.

If a future feature risks anti-cheat conflicts, it must be rejected.

---

## Code Integrity

Authenticode signing is **mandatory**, not aspirational. It is load-bearing:
the service's client-verification check depends on it, so an unsigned build
cannot authorize a UI client. The service trusts signer *keys*, pinned in
the build, not certificate authorities: builds are signed today with a
self-signed key kept on the build machine, and a CA-issued certificate is
needed only so that Windows and SmartScreen recognise the publisher
(docs/SIGNING.md). `--allow-unsigned-clients` turns the check off for
development and tests; on an installed service only an administrator can
set it.

Zerphyx is written in Rust. Memory safety is a security property here, not
a style choice: the service runs as LocalSystem and parses input from a
pipe that unprivileged processes can reach.

- `unsafe` code is confined to `zerphyx-platform`; every other crate is
  built with `#![forbid(unsafe_code)]`. Each `unsafe` block documents the
  invariant it relies on.
- All input crossing the pipe is size-checked before allocation and
  deserialized into typed messages; unknown variants and fields are rejected.

All release binaries are built with:

- `-C control-flow-guard` (Control Flow Guard)
- `/CETCOMPAT` linker flag (shadow stack)
- ASLR, high-entropy VA and DEP (on by default for the MSVC target)
- Static CRT, so no system-wide runtime is installed or depended on

`cargo clippy -D warnings` and `cargo deny` (licenses and security
advisories for every dependency) run in CI. Reproducible builds remain a
goal.

---

## Plugin Security

Plugins (deferred to v2.2) load only if signed.

A plugin *proposes* mutations; it never applies them. Proposed mutations
still pass through `SafetyValidator`, the journal, and the transaction
engine. A plugin cannot bypass the protected set, skip journaling, or
escape rollback. The worst a malicious plugin can do is propose something
that gets rejected.

---

## Secure Development Guidelines

All contributors must:

- Respect architectural boundaries
- Never call a Win32 API outside `zerphyx-platform`
- Never write `unsafe` code outside `zerphyx-platform`
- Never mutate the system outside a `Mutation`
- Never add a dependency to the service without a `cargo deny` pass
- Avoid undocumented tweaks
- Log all system-level operations
- Write deterministic execution flows

Security over speed.

---

## Data Handling

Zerphyx:

- Operates offline-first
- Makes no outbound network connections
- Collects no telemetry
- Transmits no user data

If telemetry is introduced in a future version:

- It must be strictly opt-in
- Fully documented
- Transparent
- Minimal

---

## Vulnerability Reporting

If you discover a security vulnerability, please report responsibly via:

- GitHub Issues (if public repository)
- Or designated security contact (TBD)

Include:

- Steps to reproduce
- Affected version
- Expected vs actual behavior
- Relevant logs and journal files (if applicable)

Do not publicly disclose critical vulnerabilities before review.

Findings in the IPC boundary, the client-verification path, or the
journal/recovery logic are treated as highest severity.

---

## Final Security Rule

If a feature cannot be:

- Safely validated
- Fully reversed
- Clearly documented

It must not ship.

Security and trust are foundational to Zerphyx.
