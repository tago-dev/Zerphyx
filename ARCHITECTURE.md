# Zerphyx - System Architecture

## Overview

Zerphyx follows a layered clean architecture pattern:

UI Layer → Core Layer → Services Layer → Operating System

Each layer has a strict responsibility and must not leak concerns.

---

## Layers

### 1. UI Layer

Responsible for:

- Rendering interface
- Displaying metrics
- Handling user interaction
- Emitting signals to Core

Rules:

- No system-level logic
- No registry modifications
- No process killing logic
- Communicate via controller

---

### 2. Core Layer

Responsible for:

- Orchestrating optimization flow
- Deciding what to optimize
- Validating safety rules
- Managing optimization state

Example:

ZerphyxOptimizer - activate_competitive_mode() - restore_defaults() - detect_game() - validate_environment()

Core does NOT directly manipulate Windows APIs.

---

### 3. Services Layer

Responsible for:

- Registry changes
- Power plan management
- Windows service control
- Process priority changes

This layer interacts with:

- pywin32
- subprocess
- Windows APIs

All methods must:

- Log actions
- Return operation status
- Store original values for restoration

---

## Execution Flow

User clicks "Activate Competitive Mode"

1. UI emits signal
2. Core validates admin privileges
3. Core checks running games
4. Core triggers service actions
5. Services apply OS-level changes
6. Logger records changes

---

## State Management

Optimizer should maintain:

- original_power_plan
- modified_services[]
- modified_registry_keys[]
- optimized_process_pid

This ensures safe rollback.

---

## Safety Design

Zerphyx must:

- Never disable critical Windows services
- Never modify anti-cheat related components
- Always provide restoration capability
- Fail safely if any operation errors

---

## Threading Strategy

- Long operations must use QThread
- UI must never freeze
- Services must return results asynchronously when needed

---

## Future Scalability

Architecture supports:

- Plugin-based optimization modules
- Real-time monitoring engine
- Telemetry collection (optional)
- Multi-game profile system

---

End of Architecture Document
