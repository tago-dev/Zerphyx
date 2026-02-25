# Zerphyx Architecture

## Philosophy

Zerphyx is built as a reliability-first system optimizer.

Core principles:

- Deterministic behavior
- Full reversibility
- Strict separation of concerns
- Zero unsafe tweaks
- System integrity above aggressiveness

Zerphyx does not chase artificial FPS boosts.\
It enforces a controlled competitive environment.

---

# Architectural Style

Zerphyx follows a Clean Architecture approach with strict dependency
direction:

UI → Application → Domain ← Infrastructure

- UI depends on Application
- Application depends on Domain
- Infrastructure depends on Domain (implements ports)
- Domain depends on nothing

The Domain layer must remain pure and isolated.

---

# Project Structure

zerphyx/

├── application/\
│ ├── use_cases/\
│ ├── controllers/\
│ └── recovery_manager.py\
│\
├── domain/\
│ ├── entities/\
│ ├── services/\
│ ├── ports/\
│ └── value_objects/\
│\
├── infrastructure/\
│ ├── adapters/\
│ │ └── windows/\
│ └── logging_and_config/\
│\
├── plugins/\
├── ui/\
├── state/\
├── logs/\
└── main.py

---

# Layer Responsibilities

## 1. UI Layer

Responsible for:

- Rendering interface
- Displaying metrics and state
- Triggering use cases
- Showing feedback and errors

Rules:

- No Windows API calls
- No registry manipulation
- No business logic
- No system mutation

UI only talks to Application layer.

---

## 2. Application Layer

Responsible for:

- Orchestrating use cases
- Managing execution flow
- Handling transaction boundaries
- Coordinating rollback
- Managing recovery

Examples:

- ActivateCompetitiveMode
- RestoreSystemState
- AnalyzeEnvironment
- RunDiagnostics

Application never directly interacts with Windows APIs.

---

## 3. Domain Layer (Core of Zerphyx)

This is the heart of the system.

### Entities

- OptimizationSession
- SystemSnapshot
- OptimizationAction

### Services

- OptimizationPolicyEngine
- SafetyValidator
- OptimizationPipeline

### Ports (Interfaces)

- PowerPort
- ProcessPort
- RegistryPort
- ServicePort
- LoggerPort

The Domain defines what must happen --- not how.

No external dependencies allowed here.

---

## 4. Infrastructure Layer

Responsible for concrete implementations:

- Windows API interaction
- Registry modification
- Power plan changes
- Service control
- Process priority adjustment
- Logging implementation
- Configuration loading

Infrastructure implements Domain ports.

If Zerphyx is rewritten in Rust later, only this layer changes.

---

# Optimization Execution Model

Zerphyx uses a deterministic pipeline.

## OptimizationPipeline

Execution order:

1.  Environment validation
2.  Safety validation
3.  Snapshot creation
4.  Apply power configuration
5.  Apply service adjustments
6.  Apply process priority
7.  Verification
8.  Session persistence

If any step fails:

- Immediate rollback
- Session marked as failed
- Detailed logging

No partial application allowed.

---

# Snapshot & Rollback System

Zerphyx operates transactionally.

Before applying any change:

- A full snapshot of targeted components is captured.
- Snapshot is persisted to disk.
- Snapshot is versioned.

Location:

%APPDATA%/Zerphyx/state/

Example:

state/session\_`<uuid>`{=html}.json

Snapshot includes:

- Previous power plan
- Modified services and original states
- Modified registry keys and original values
- Modified process priorities
- Timestamp
- Session status

Session states:

- active
- restored
- failed
- crashed

Rollback is always possible as long as snapshot exists.

---

# Recovery Manager

On application startup:

1.  Check for active sessions
2.  Detect inconsistent state
3.  Prompt user for restoration
4.  Offer automatic rollback

If Zerphyx crashes mid-optimization, system must not remain in an
unknown state.

Recovery Manager is mandatory for reliability.

---

# Safety Model

Zerphyx must:

- Never disable critical Windows services
- Never modify anti-cheat components
- Never alter system boot configuration (BCD)
- Never apply undocumented or unsafe tweaks
- Always validate admin privileges
- Fail safely

SafetyValidator enforces hardcoded protection rules.

If safety cannot be guaranteed, optimization is aborted.

---

# State Management

Each optimization run creates an OptimizationSession:

Attributes:

- id
- started_at
- applied_actions
- snapshot_reference
- status
- integrity_hash

Session must be persisted before applying modifications.

State must survive application crash.

---

# Logging System

All system-level changes must be logged.

Two log streams:

- app.log (application flow)
- system_changes.log (OS mutations)

Each log entry must include:

- Timestamp
- Operation type
- Previous value
- New value
- Result
- Error (if any)

No silent failures.

---

# Plugin System (Future-Ready)

Plugins extend optimization logic without modifying core.

Plugin contract:

validate()\
snapshot()\
apply()\
rollback()

Plugins must respect safety rules and transaction boundaries.

Initially empty. Architecture prepared.

---

# Non-Goals (Deliberate Constraints)

Zerphyx does not:

- Inject into game processes
- Hook memory
- Modify anti-cheat behavior
- Promise artificial FPS increases
- Depend on cloud services to function

Zerphyx is offline-first.

---

# Design Priorities

1.  Stability over aggressiveness
2.  Reversibility over performance claims
3.  Determinism over experimentation
4.  Transparency over gimmicks

If a tweak increases risk, it is rejected.

---

# Future Evolution Path

When product maturity is achieved:

- Telemetry Engine
- Performance scoring
- Multi-game profiles
- Cloud sync (optional)
- Infrastructure rewrite in Rust (if needed)

None of these are required for initial release.

Reliability comes first.

---

# Final Principle

Zerphyx is not a booster.

It is a controlled competitive environment manager.

If the system cannot be safely restored, the feature does not ship.
