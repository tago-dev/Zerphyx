# Zerphyx - AI Development Context

## Project Overview

Zerphyx is a competitive FPS performance optimization desktop application built with Python and PyQt6.

The goal is to provide system-level performance enhancements for FPS games like:

- Counter-Strike 2
- Valorant

This application does NOT provide cheats or game manipulation.
It focuses on:

- System optimization
- Latency reduction
- Process prioritization
- Resource cleanup
- Power profile tuning

---

## Core Philosophy

- Clean Architecture
- Separation of concerns
- No logic inside UI layer
- Safe Windows-level modifications
- Reversible optimizations
- Competitive performance focus

---

## Tech Stack

- Python 3.11+
- PyQt6 (UI)
- psutil (process monitoring)
- pywin32 (Windows interaction)
- subprocess (system commands)

---

## Project Structure

zerphyx/
│
├── core/
│ ├── optimizer.py
│ ├── fps_mode.py
│ ├── latency.py
│ ├── system_tweaks.py
│ └── process_manager.py
│
├── services/
│ ├── windows_service_manager.py
│ ├── registry_manager.py
│ └── power_manager.py
│
├── ui/
│ ├── main_window.py
│ ├── dashboard.py
│ └── components/
│
├── utils/
│ ├── logger.py
│ └── config.py

---

## Architectural Rules

1. UI must never contain system logic.
2. Core layer orchestrates optimization logic.
3. Services layer interacts directly with Windows APIs.
4. All system changes must be reversible.
5. All optimizations must be safe and validated.

---

## Competitive Mode Behavior

When activated:

- Switch power plan to High Performance
- Disable unnecessary background services
- Clean standby memory
- Prioritize detected game process
- Apply network tweaks
- Log all actions

When deactivated:

- Restore original power plan
- Re-enable disabled services
- Restore registry values

---

## Game Detection

The system should detect running processes such as:

- cs2.exe
- VALORANT-Win64-Shipping.exe

If detected:

- Automatically increase process priority
- Optionally apply CPU affinity optimization

---

## Performance Principles

Zerphyx does NOT:

- Inject into games
- Modify game memory
- Bypass anti-cheat
- Manipulate packets

Zerphyx DOES:

- Optimize OS environment
- Reduce latency sources
- Improve consistency
- Reduce background interference

---

## Logging System

All system modifications must:

- Be logged
- Include timestamp
- Include original state
- Allow restoration

---

## Security Constraints

- Must require Administrator privileges
- Must validate critical services before stopping
- Must prevent disabling essential Windows components
- Must include safety fallback

---

## Future Roadmap

- Real-time performance dashboard
- System health monitoring
- Auto optimization on game launch
- Lightweight tray mode
- Export logs
- Installer with privilege elevation

---

## Coding Standards

- Use type hints
- Follow PEP8
- Avoid global state
- Prefer composition over inheritance
- Keep functions small and testable

---

## Brand Identity

Product Name: Zerphyx  
Tagline: Domine cada frame.

Focus:

- Clean
- Aggressive
- Minimal
- Competitive
- High-performance
