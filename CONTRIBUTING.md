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

- `zerphyx-core` must have zero external dependencies. No Win32, no Qt,
  no I/O, no clock, no randomness --- all of it arrives through ports.
- `zerphyx-platform` implements domain ports. Never the reverse.
- No Win32 type may appear in a port signature. Registry values cross the
  boundary as `RegistryValue`, never as `HKEY` or `DWORD`.
- The UI contains no business logic and links only `zerphyx-ipc`.
- No cross-layer shortcuts.

Most of this is enforced by CMake --- core builds without the Win32 SDK on
its include path, and the UI target cannot link the platform library. If
you find yourself fighting the build graph to place a file, the file is in
the wrong layer.

Pull requests violating architecture boundaries will be rejected.

---

## System Mutation Rules

Any feature that modifies the registry, adjusts services, changes power
plans, alters process priorities, or touches timer resolution **must
express the change as a `Mutation`**:

```cpp
struct Mutation {
    MutationKind   kind;
    std::wstring   target;
    MutationValue  before;          // captured, never assumed
    MutationValue  after;
    bool           existed_before;  // "restore to X" vs "delete"
    MutationStatus status;
};
```

This is the whole contract. A `Mutation` is automatically journaled,
applied, verified, and rolled back by `Transaction` --- you do not write
that logic, and you must not write around it.

Code that mutates the system without producing a `Mutation` cannot be
journaled and cannot be recovered after a crash. It will not be merged.

Every new mutation kind needs:

1.  A port method that **captures** current state without changing it
2.  A port method that **applies** a target value
3.  A port method that **reverts** to a captured value
4.  Handling for `existed_before == false` (revert means delete, not
    write-a-default)
5.  Validation coverage in `SafetyValidator`
6.  An entry in the policy table with a Microsoft documentation reference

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

The protected service set is `constexpr` and compiled in. It is not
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

- C++20. MSVC with `/W4 /WX /permissive-`; warnings are errors.
- Prefer value semantics; use `std::unique_ptr` for ownership across ports.
- No global mutable state. Dependencies arrive through constructors.
- No silent failures. Every fallible operation returns an `ActionResult`
  or throws; nothing swallows an error.
- No raw Win32 handles escaping `zerphyx-platform`. Wrap in RAII.
- Structured logging through `ILogSink` --- never `printf`, never
  `OutputDebugString` in committed code.
- Keep functions small and focused. Document public headers.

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
| unit | `ctest --preset unit` | nothing --- runs on any OS, no admin |
| platform | `ctest --preset platform` | Windows + admin, VM snapshot |
| crash | `ctest --preset crash` | VM snapshot, nightly |

- Domain and application logic is tested against `tests/fakes` --- in-memory
  port implementations, including a journal that can be told to fail at
  record *N*. Use them; do not reach for a mocking framework.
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

The C++ rewrite is in progress --- see `MIGRATION.md` for the phased plan
and current position.

During migration, **behavioral parity with v1 is the acceptance bar**. New
optimization features are out of scope until cutover, because they destroy
the ability to test v2 against v1.

---

## Where Help Is Welcome

- Journal robustness and crash-tier test coverage
- Win32 adapter implementations
- ETW watcher hardening and the WMI fallback path
- Qt 6 UI port (1:1 with v1 --- redesign is a separate milestone)
- Static analysis and CI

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
