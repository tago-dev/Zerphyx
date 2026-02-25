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
- Hook memory
- Modify anti-cheat components
- Alter Windows boot configuration (BCD)
- Promise artificial FPS boosts
- Apply undocumented "forum tweaks"
- Operate as a cheat

Zerphyx optimizes the system environment --- not the game.

---

## Core Principles

1.  Stability over aggressiveness\
2.  Reversibility over risky tweaks\
3.  Determinism over experimentation\
4.  Transparency over gimmicks

If a tweak increases risk, it does not ship.

---

## Key Features

- Competitive Mode (one-click activation)
- Transactional optimization pipeline
- Full system snapshot before changes
- Automatic rollback capability
- Crash-safe recovery system
- Detailed logging of all system mutations
- Offline-first operation

---

## How It Works

When Competitive Mode is activated:

1.  Environment validation
2.  Safety validation
3.  Snapshot creation
4.  Controlled system optimization
5.  Verification
6.  Session persistence

If any step fails:

- Immediate rollback
- State marked as failed
- Error logged

No partial optimizations are allowed.

---

## Architecture Overview

Zerphyx follows a Clean Architecture approach:

UI → Application → Domain ← Infrastructure

- Domain defines rules and interfaces
- Infrastructure implements Windows adapters
- Application orchestrates use cases
- UI remains thin and logic-free

See `ARCHITECTURE.md` for detailed technical documentation.

---

## Project Structure

zerphyx/

├── application/\
├── domain/\
├── infrastructure/\
├── plugins/\
├── ui/\
├── state/\
├── logs/\
└── main.py

---

## Snapshot & Rollback System

Every optimization session:

- Creates a snapshot
- Persists it to disk
- Tracks all applied changes
- Allows full restoration

If Zerphyx crashes, Recovery Manager restores system integrity on next
launch.

System state is never left in an unknown condition.

---

## Installation (Development)

1.  Clone repository

2.  Create virtual environment

3.  Install requirements:

    pip install -r requirements.txt

4.  Run:

    python run.py

---

## Requirements

- Windows 10 / 11
- Python 3.10+
- Administrator privileges

---

## Roadmap

Phase 1: - Reliable Competitive Mode - Robust Snapshot & Rollback -
Recovery Manager

Phase 2: - Multi-game optimization profiles - Plugin system activation

Future: - Performance analyzer - Optional telemetry - Infrastructure
rewrite in Rust (if required)

Reliability comes first.

---

## Security & Safety

Zerphyx never modifies:

- Anti-cheat systems
- Critical Windows services
- Boot configuration

All operations are logged and reversible.

---

## License

TBD

---

## Tagline

Domine cada frame.
