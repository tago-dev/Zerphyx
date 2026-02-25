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

Dependency direction must remain:

UI → Application → Domain ← Infrastructure

### Rules:

- Domain must have zero external dependencies.
- Infrastructure implements Domain ports.
- UI contains no business logic.
- Windows API calls are restricted to Infrastructure layer.
- No cross-layer shortcuts.

Pull requests violating architecture boundaries will be rejected.

---

## System Mutation Rules

Any feature that:

- Modifies registry
- Adjusts services
- Changes power plans
- Alters process priorities

Must:

1.  Implement snapshot()
2.  Implement apply()
3.  Implement rollback()
4.  Log all changes
5.  Be validated by SafetyValidator

No exceptions.

---

## Safety Constraints

Contributions must NEVER:

- Disable Windows Defender
- Modify anti-cheat components
- Alter BCD or boot configuration
- Inject into game processes
- Use undocumented system tweaks
- Attempt privilege escalation

Unsafe optimizations will be rejected immediately.

---

## Code Standards

- Follow Clean Architecture boundaries.
- Write deterministic logic.
- Avoid global mutable state.
- Avoid silent failures.
- Use structured logging.
- Keep functions small and focused.
- Document public interfaces.

---

## Logging Requirements

Every system-level change must log:

- Timestamp
- Operation type
- Previous value
- New value
- Result
- Error (if any)

No system mutation without logging.

---

## Snapshot & Rollback Compliance

All system modifications must be:

- Snapshotted before execution
- Persisted to disk
- Fully reversible

If rollback cannot be guaranteed, the feature cannot ship.

---

## Testing Guidelines

Before submitting a pull request:

- Test on Windows 10 and/or Windows 11
- Validate rollback manually
- Simulate failure mid-execution
- Ensure Recovery Manager restores correctly
- Review logs for completeness

Zerphyx must never leave system state inconsistent.

---

## Pull Request Process

1.  Fork repository

2.  Create feature branch

3.  Follow architectural constraints

4.  Write clear commit messages

5.  Open Pull Request with:
    - Description of change
    - Safety considerations
    - Rollback explanation
    - Test results

Pull requests may be rejected if they compromise reliability.

---

## Feature Acceptance Criteria

A feature is accepted only if:

- It respects architecture
- It respects safety rules
- It is reversible
- It is logged
- It does not introduce instability

Performance gain alone is not sufficient justification.

---

## Future Evolution

Areas open for contribution:

- Recovery Manager improvements
- Snapshot robustness
- Plugin system enhancements
- Logging improvements
- Deterministic optimization pipeline refinement

Not open for contribution:

- Unsafe registry tweaks
- Aggressive experimental hacks
- Anti-cheat related behavior

---

## Final Rule

If you are unsure whether a tweak is safe:

Do not implement it.

Zerphyx protects system integrity first.
