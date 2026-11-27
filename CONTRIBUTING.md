# CONTRIBUTING.md

Thank you for your interest in contributing to Zerphyx.

Zerphyx is a reliability-first system optimizer. Contributions must
prioritize stability, reversibility, and architectural discipline over
feature velocity.

---

## Core Philosophy

Before contributing, understand:

- Zerphyx is NOT a booster.
- Zerphyx does NOT chase unsafe tweaks.
- Zerphyx values determinism over experimentation.
- Every system mutation must be reversible.

If a contribution increases risk or reduces system integrity, it will
not be accepted.

---

## Architecture Rules (Non-Negotiable)

Read `ARCHITECTURE.md` first. The dependency direction is:

```
application → domain ← platform
```

with the UI and the service separated by a process and privilege boundary:

```
Zerphyx.exe  ──[named pipe]──►  zerphyxd.exe
(medium IL)                     (LocalSystem)
```

### Rules

- `zerphyx-core` must have zero dependencies --- its `[dependencies]` table
  stays empty. No Win32, no UI, no I/O, no clock, no randomness --- all of it
  arrives through traits.
- `zerphyx-platform` implements domain traits. Never the reverse.
- No Win32 type may appear in a trait signature. Values cross the boundary
  as `MutationValue`, never as `HKEY` or `DWORD`.
- The UI contains no business logic and depends only on `zerphyx-ipc` for
  anything that reaches the service.
- `unsafe` code is allowed only in `zerphyx-platform`.
- No cross-layer shortcuts.

Most of this is enforced by Cargo --- a crate can only use what its
`Cargo.toml` declares, `zerphyx-core` declares nothing, and the UI crate does
not declare the platform crate. CI checks both. If you find yourself adding a
dependency to make a file compile, the file is in the wrong crate.

Pull requests violating architecture boundaries will be rejected.

---

## System Mutation Rules

Any feature that modifies the registry, adjusts services, changes power
plans, alters process priorities, or touches timer resolution **must
express the change as a `Mutation`**:

```rust
pub struct Mutation {
    pub kind: MutationKind,
    pub target: String,             // UTF-8; converted to UTF-16 only in platform
    pub before: MutationValue,      // captured, never assumed
    pub after: MutationValue,
    pub existed_before: bool,       // "restore to X" vs "delete"
    pub status: MutationStatus,
}
```

This is the whole contract. A `Mutation` is automatically journaled,
applied, verified, and rolled back by `Transaction` --- you do not write
that logic, and you must not write around it.

Code that mutates the system without producing a `Mutation` cannot be
journaled and cannot be recovered after a crash. It will not be merged.

Every new mutation kind needs:

1.  A `MutationAdapter` implementation whose `capture` reads current state
    without changing it
2.  `apply`, writing the target value
3.  `verify`, reading it back
4.  `revert`, restoring the captured value
5.  Handling for `existed_before == false` (revert means delete, not
    write-a-default)
6.  Validation coverage in `SafetyValidator` --- the validator matches on
    `MutationKind` without a wildcard arm, so a new variant does not compile
    until it is handled
7.  Recovery coverage: `RecoveryManager` must be able to tell whether a
    journal target of the new kind is one the policy can produce
8.  An entry in the policy table with a Microsoft documentation reference

---

## Safety Constraints

Contributions must NEVER:

- Disable Windows Defender
- Modify anti-cheat components
- Alter BCD or boot configuration
- Inject into game processes
- Install or modify kernel drivers
- Use undocumented system tweaks
- Attempt privilege escalation
- Widen the pipe DACL or weaken client verification

The protected service set is a `const` array compiled into the core. It is not
configurable, not overridable by plugins, and not a runtime setting. PRs
that make it configurable will be rejected on principle.

Unsafe optimizations will be rejected immediately.

---

## Tweak Provenance

Every entry in the policy table must cite current Microsoft documentation
for Windows 10/11. "It works on my machine", forum posts, and YouTube
benchmarks are not sources.

Undocumented tweaks are rejected regardless of measured benefit. This rule
has removed tweaks that were already shipping --- it applies to existing
code, not just new code.

---

## Code Standards

- Rust stable, the version pinned in `rust-toolchain.toml`.
- `cargo fmt` and `cargo clippy --all-targets -- -D warnings` must pass;
  warnings are errors.
- `unused_must_use` is denied workspace-wide. Never discard a `Result` or an
  `ActionResult` with `let _ =`; if a failure is genuinely survivable, log it
  and say why in a comment (see `mark(Verified)` in `ARCHITECTURE.md`).
- No `unwrap()` or `expect()` outside tests, except on invariants that are
  documented at the call site.
- `unsafe` only in `zerphyx-platform`. Every `unsafe` block carries a
  `// SAFETY:` comment stating the invariant it relies on.
- No raw Win32 handles escaping `zerphyx-platform`. Wrap each in a type that
  implements `Drop`.
- No global mutable state. Dependencies arrive through constructors.
- No silent failures. Every fallible operation returns a `Result` or an
  `ActionResult`; nothing swallows an error.
- Structured logging through `LogSink` / `tracing` --- never `println!`,
  `eprintln!` or `dbg!` in committed code (the CLI's user-facing output is
  the exception).
- New dependencies must pass `cargo deny check` (licenses and advisories)
  and be justified in the PR.
- Keep functions small and focused. Document public items.

---

## Logging Requirements

Every system-level change logs: timestamp, session id, mutation kind,
target, previous value, new value, result, and error if any.

Mutation logging flows through the journal, so a log line and a journal
record cannot disagree. Do not add a parallel logging path for mutations.

---

## Testing Guidelines

Three tiers, and a PR must state which it touched:

| Tier | Command | Needs |
|---|---|---|
| unit | `cargo test -p zerphyx-core` | nothing --- runs on any OS, no admin |
| platform | `cargo test -p zerphyx-platform --features platform-tests` | Windows + admin, VM snapshot |
| crash | `cargo test --test crash --features platform-tests` | VM snapshot, nightly |

- Domain and application logic is tested against `zerphyx-testkit` ---
  in-memory implementations of every trait, including a journal that can be
  told to fail at record *N*. Use them; do not reach for a mocking framework.
- Journal format changes require property tests (`proptest`) in addition to
  the truncate-at-every-byte test.
- Any new mutation kind requires a platform test that applies and reverts
  for real.
- Any change to `Transaction`, the journal format, or `RecoveryManager`
  requires crash-tier coverage: terminate at every mutation boundary, then
  assert bit-identical restoration.

Zerphyx must never leave system state inconsistent.

---

## Pull Request Process

1.  Fork the repository
2.  Create a feature branch
3.  Follow the architectural constraints above
4.  Write clear commit messages
5.  Open a Pull Request stating:
    - Description of change
    - Safety considerations
    - Which mutations are introduced and how they revert
    - Documentation reference for any new tweak
    - Test tiers run, with results

Pull requests may be rejected if they compromise reliability.

---

## Feature Acceptance Criteria

A feature is accepted only if:

- It respects the architecture
- It respects the safety rules
- It is expressed as journaled mutations
- It is reversible, including after process termination
- It is logged
- It does not introduce instability

Performance gain alone is not sufficient justification.

---

## Migration Status

The Rust rewrite is in progress --- see `MIGRATION.md` for the phased plan
and current position. The C++ tree under `src/` and `tests/*.cpp` is the
reference being ported; fix bugs there only if the fix is also carried into
the Rust port, and do not add features to it.

During migration, **behavioral parity with v1 is the acceptance bar**. New
optimization features are out of scope until cutover, because they destroy
the ability to test v2 against v1.

---

## Where Help Is Welcome

- Journal robustness and crash-tier test coverage
- Porting C++ tests and adapters to Rust
- Win32 adapter implementations
- ETW watcher hardening and the polling fallback path
- Slint UI port (1:1 with v1 --- redesign is a separate milestone)
- WiX installer
- `clippy`, `cargo-deny` and CI

Not open for contribution:

- Unsafe or undocumented registry tweaks
- Aggressive experimental hacks
- Anything touching anti-cheat behavior
- UI redesign during the migration

---

## Final Rule

If you are unsure whether a tweak is safe:

Do not implement it.

Zerphyx protects system integrity first.
