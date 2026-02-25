## Security Policy

Zerphyx is a reliability-first system optimizer.\
Security, system integrity, and user trust are non-negotiable.

This document defines security boundaries, reporting process, and
operational constraints.

---

## Security Principles

1.  No game process injection\
2.  No memory hooking\
3.  No anti-cheat interaction\
4.  No undocumented system modifications\
5.  No boot configuration (BCD) edits\
6.  No privilege escalation exploits

Zerphyx operates strictly within documented Windows APIs and
administrative permissions explicitly granted by the user.

---

## Operational Boundaries

Zerphyx WILL:

- Modify power plans (reversible)
- Adjust process priority (reversible)
- Control non-critical Windows services (validated)
- Modify specific registry keys (snapshotted & reversible)
- Log all system mutations

Zerphyx WILL NOT:

- Disable Windows Defender
- Modify anti-cheat services
- Inject into game processes
- Modify kernel drivers
- Tamper with system boot configuration
- Install background daemons without user consent

---

## Snapshot & Rollback Enforcement

All system modifications are:

- Snapshotted before execution
- Persisted to disk
- Transactional
- Fully reversible

If an operation fails:

- Automatic rollback is triggered
- Session marked as failed
- Logs preserved for inspection

System state is never intentionally left inconsistent.

---

## Privilege Model

Zerphyx requires:

- Explicit administrator privileges
- User-initiated execution

Zerphyx does NOT:

- Bypass UAC
- Attempt hidden elevation
- Operate silently in background without user awareness

---

## Anti-Cheat Compliance

Zerphyx does not:

- Interact with anti-cheat software
- Hook game processes
- Modify game memory
- Inject DLLs

Zerphyx optimizes the operating system environment only.

If future features risk anti-cheat conflicts, they must be rejected.

---

## Vulnerability Reporting

If you discover a security vulnerability:

Please report responsibly via:

- GitHub Issues (if public repository)
- Or designated security contact (TBD)

Include:

- Steps to reproduce
- Affected version
- Expected vs actual behavior
- Relevant logs (if applicable)

Do not publicly disclose critical vulnerabilities before review.

---

## Secure Development Guidelines

All contributors must:

- Respect architectural boundaries
- Avoid direct Windows API calls outside Infrastructure layer
- Avoid undocumented tweaks
- Ensure every mutation is reversible
- Log all system-level operations
- Write deterministic execution flows

Security over speed.

---

## Data Handling

Zerphyx currently:

- Operates offline-first
- Does not collect telemetry by default
- Does not transmit user data

If telemetry is introduced in future versions:

- It must be strictly opt-in
- Fully documented
- Transparent
- Minimal

---

## Code Integrity

Recommended future improvements:

- Code signing for release builds
- Binary integrity verification
- Reproducible builds
- Static analysis in CI pipeline

---

## Final Security Rule

If a feature cannot be:

- Safely validated
- Fully reversed
- Clearly documented

It must not ship.

Security and trust are foundational to Zerphyx.
