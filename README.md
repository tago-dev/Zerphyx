# Zerphyx

Zerphyx is a Competitive Environment Optimizer for Windows.

It is designed to deliver measurable competitive advantage through safe,
controlled operating system optimization --- without unsafe tweaks, fake
FPS claims, or system instability.

---

## Mission

Deliver measurable competitive advantage through operating system
optimization --- safely and ethically.

---

## What Zerphyx Is

- A reliability-first system optimizer
- A competitive environment controller
- A reversible optimization tool
- A deterministic performance stabilizer

Zerphyx focuses on:

- Frame consistency
- Background process control
- Power configuration discipline
- System stability
- Safe rollback

---

## What Zerphyx Is NOT

Zerphyx does NOT:

- Inject into game processes
- Hook memory or install kernel drivers
- Modify anti-cheat components
- Alter Windows boot configuration (BCD)
- Promise artificial FPS boosts
- Apply undocumented "forum tweaks"
- Operate as a cheat

Zerphyx optimizes the system environment --- not the game.

---

## Core Principles

1.  Stability over aggressiveness
2.  Reversibility over risky tweaks
3.  Determinism over experimentation
4.  Least privilege over convenience
5.  Transparency over gimmicks

If a tweak increases risk, it does not ship.

---

## Key Features

- Competitive Mode (one-click activation)
- Transactional optimization pipeline
- Write-ahead journal --- pre-state is durable before anything is applied
- Crash-safe recovery, even if the process is killed mid-transaction
- Privilege separation --- the UI never holds the power to mutate the OS
- Event-driven game detection (ETW), no polling
- Detailed logging of every system mutation
- Offline-first operation

---

## How It Works

Every system change in Zerphyx is a `Mutation`. There is no other path.
When Competitive Mode is activated, mutations run through six phases:

1.  **plan** --- the policy engine produces an ordered mutation set
2.  **capture** --- each adapter records the current state. Read-only.
3.  **persist** --- pre-state is written and fsync'd to the journal
4.  **apply** --- mutations execute, each marked in the journal as it lands
5.  **verify** --- live state is re-read and compared to intent
6.  **commit** --- the session is marked complete

Phase 3 is the point of no return, and it happens *before* the first write.
If anything fails after it --- including a crash or a power loss --- the
journal contains every original value, and recovery restores them.

No partial optimizations are ever left in place.

---

## Architecture Overview

Zerphyx runs as two processes with different privileges:

```
Zerphyx.exe          named pipe          zerphyxd.exe
(Slint, medium IL) ◄─────────────────►  (Windows service, LocalSystem)
no UAC prompt        ACL + Authenticode   owns all system mutation
```

The service is the only component that can change the system. The UI crate
does not depend on the platform crate, so it physically cannot touch the
registry.

Internally the service follows Clean Architecture:

```
application → domain ← platform
```

- Domain defines rules, entities, and ports --- and depends on nothing
- Platform implements those ports with Win32 APIs
- Application orchestrates use cases and transaction boundaries

The dependency rule is enforced by the Cargo crate graph, not by convention:
the core crate declares no dependencies and contains no `unsafe` code.

See `ARCHITECTURE.md` for the full technical documentation.

---

## Project Status

Zerphyx is being rewritten in Rust. This README describes the target (v2).

| Version | Language | Status |
|---|---|---|
| v1 | Python / PyQt6 | Shipping today |
| v2 (first attempt) | C++20 | Core, journal and Win32 adapters done; being ported to Rust |
| v2 | Rust | In progress --- see `MIGRATION.md` |

---

## Project Structure

```
zerphyx/
├── crates/
│   ├── zerphyx-core/      domain + application (no dependencies, no unsafe)
│   ├── zerphyx-platform/  Win32 adapters, file journal
│   ├── zerphyx-ipc/       named pipe protocol
│   ├── zerphyx-testkit/   in-memory fakes for tests
│   ├── zerphyxd/          zerphyxd.exe      (Windows service, LocalSystem)
│   ├── zerphyx-ui/        Zerphyx.exe       (Slint client, no elevation)
│   └── zerphyx-cli/       zerphyx-cli.exe   (headless client)
├── policy/policy.toml     canonical policy table
├── tests/                 platform · crash
├── installer/             WiX (MSI)
└── docs/
```

---

## Journal & Recovery

Every session writes an append-only journal to
`%ProgramData%\Zerphyx\journal\<session-uuid>.zjl`, CRC-protected per record.

On service start, any journal without a commit record is replayed backward:
every mutation that may have landed is reverted, in reverse order, after its
target is checked against the policy table. Because the
service starts at boot, this runs even if the user never opens the UI again.

System state is never left in an unknown condition.

---

## Building from Source

Requirements:

- Windows 10 21H2 or later / Windows 11
- Rust stable (the exact version is pinned in `rust-toolchain.toml`) with
  the `x86_64-pc-windows-msvc` target
- Visual Studio 2022 Build Tools (MSVC linker and Windows SDK)
- WiX Toolset, only to build the installer

```
cargo build --release
cargo test -p zerphyx-core
```

The core test tier needs no administrator rights and no Windows-specific
state; it also runs on Linux. Adapter and crash-recovery tests
(`cargo test --features platform-tests`) mutate real system state and are
intended for a VM snapshot.

Installing the service requires an elevated prompt:

```
.\target\wix\Zerphyx.msi
```

---

## Runtime Requirements

- Windows 10 21H2 or later / Windows 11
- Administrator privileges **at install time only** --- the UI runs
  unelevated afterward

---

## Roadmap

**v2.0** --- Native rewrite
- Rust core with a write-ahead transactional journal
- Privilege-separated service and client
- Slint UI at parity with v1
- MSI installer that registers the service

**v2.1**
- Multi-game optimization profiles
- Performance analyzer

**v2.2+**
- Plugin system (signed DLLs that *propose* mutations; the core still
  validates, journals, and rolls back)
- Optional telemetry

Reliability comes first.

---

## Security & Safety

Zerphyx never modifies:

- Anti-cheat systems
- Critical Windows services
- Boot configuration

`SafetyValidator` enforces a compiled-in protected set that is not
configurable and not plugin-overridable. Every tweak in the policy table
carries a Microsoft documentation reference.

All operations are logged and reversible. See `SECURITY.md`.

---

## License

TBD

---

## Tagline

Domine cada frame.
