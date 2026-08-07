# Migration: Python/PyQt6 → C++20

Path from the v1 codebase to the architecture in `ARCHITECTURE.md`.

## Ground truth (v1)

| Layer | LOC | Fate |
|---|---|---|
| `domain/` | 902 | Port to `zerphyx-core` |
| `application/` | 292 | Port to `zerphyx-core/app` |
| `infrastructure/` | 1,968 | Rewrite as `zerphyx-platform` (Win32 APIs, not subprocess) |
| `ui/` | 2,346 | Port to Qt 6 C++ Widgets — structure and QSS carry over |
| `tests/` | 2,257 | **Becomes the specification.** Port to Catch2. |

Total ≈ 7,765 LOC. Estimate: **10–12 weeks**.

## Strategy

Not a big bang. Order is by *risk* — the riskiest, least reversible part
(the transactional engine) is built and proven first, against fakes,
before a single Win32 call is written.

v1 stays runnable and shippable until phase 4 completes.

---

## Phase 0 — Freeze the contract ✅ COMPLETE

The single most valuable week. Nothing is written in C++ yet.

> **Status:** done. 187 tests green (162 ported + 25 new architecture
> guards). Domain imports zero infrastructure. Policy table canonical in
> `policy/policy.toml`. Audit in `docs/POLICY_AUDIT.md` — 4 tweaks found
> to be verified no-ops, 1 undocumented. Behavior unchanged.

1. **Extract the policy spec.** Everything hardcoded in
   `infrastructure/logging_and_config/settings.py` — the 7 registry tweaks,
   the 4 tunable services, the 15-entry critical set, the 13 game
   executables, the High Performance GUID — becomes a canonical
   `policy.toml` consumed by v1 and v2 alike. Diverging tweak tables
   between the two implementations would be invisible and dangerous.

2. **Fix defect #1 in Python.** Move `OptimizationResult` from
   `infrastructure/logging_and_config/settings.py` into `domain/`. Introduce
   `LoggerPort` and `SessionStorePort`; strip the `infrastructure` imports
   out of `domain/ports/*.py` and `domain/services/optimizer.py`, and remove
   the inline `import psutil` from `optimizer.py:check_and_optimize_running_game`.

   This is not busywork — it makes the Python domain tests genuinely
   port-agnostic, so they become the golden spec for phase 1 instead of a
   pile of infrastructure-coupled assertions.

3. **Audit tweak provenance.** Every entry gets a Microsoft documentation
   link or is dropped. Start with `TcpAckFrequency`/`TCPNoDelay` — see the
   safety section of `ARCHITECTURE.md`.

**Exit:** `pytest` green with a domain that imports nothing from
`infrastructure`. Policy table lives in one file.

---

## Phase 1 — Core + fakes ✅ COMPLETE

Pure C++20. **No Win32. No Qt. No I/O.**

> **Status:** done. 44 Catch2 test cases / 155 assertions green, compiled
> with `/W4 /WX /permissive-`. `zerphyx-core` links nothing — asserted at
> configure time by a guard in the root `CMakeLists.txt`.
>
> Two design changes from the original plan, both recorded in
> `ARCHITECTURE.md`: `Mutation::target` is UTF-8 `std::string` rather than
> `std::wstring`, and all five mutation kinds share one `IMutationAdapter`
> interface instead of five ad-hoc ports.
>
> The exhaustive journal-failure sweep found two real defects in
> `Transaction` on its first run — a silently discarded `mark(Verified)`
> result, and a commit failure that reported failure while leaving the
> system modified. Both fixed, both now regression-guarded.
>
> **Linux build:** wired into CI (`.github/workflows/ci.yml`, job
> `core-linux`) but never executed locally — no Linux toolchain, no WSL, no
> Docker on the development machine. Until that job runs green on a push,
> "platform-free" rests on the absence of platform includes and the empty
> link list, not on an actual compile. The Linux job also applies
> `-Wconversion`, `-Wold-style-cast` and `-Wshadow`, which MSVC does not
> check — expect it to surface something on first run.

- All 9 ports as abstract classes
- `Mutation`, `OptimizationSession`, `GameProfile`, `ActionResult`
- `PolicyEngine`, `SafetyValidator`
- `Transaction` — all six phases, plus `rollback()`
- The four use cases
- `tests/fakes/`: in-memory implementation of every port, including a
  fake journal that can be told to fail at record *N*
- Port the Python domain/application tests to Catch2

The fake journal is what lets crash semantics be tested exhaustively at
this stage — every failure point, in milliseconds, without a VM.

**Exit:** Catch2 suite covers everything the Python domain suite covered,
plus injected-failure cases v1 never tested. Core compiles on Linux
(a useful proof that it is genuinely platform-free).

---

## Phase 2 — Journal + platform (2–3 weeks)

Real disk, real Win32.

- `file_journal.cpp`: the `.zjl` format, `WriteFile` + `FlushFileBuffers`,
  CRC32C per record, truncate-at-first-bad-record recovery
- Adapters in order of blast radius, safest first:
  1. `power_adapter` — `PowerGetActiveScheme` / `PowerSetActiveScheme`
  2. `timer_adapter` — `NtSetTimerResolution`
  3. `process_adapter` — `SetPriorityClass`
  4. `service_adapter` — `ChangeServiceConfigW`
  5. `registry_adapter` — last; the only one that writes HKLM
- `etw_process_watcher` replacing the WMI watcher
- ACL setup for `%ProgramData%\Zerphyx\`

Each adapter lands with a `tests/platform` test that applies and reverts
for real on a VM snapshot.

**Exit criterion — this is the gate for the whole rewrite:**
`TerminateProcess` on the harness at every mutation boundary; on restart,
recovery restores state bit-identical to pre-transaction. Automated,
every boundary, every adapter.

---

## Phase 3 — Service + IPC (2 weeks)

- `zerphyx-ipc`: envelope, message set, `pipe_server` / `pipe_client`
- `pipe_security.cpp`: explicit DACL, `GetNamedPipeClientProcessId`,
  Authenticode chain verification
- `zerphyxd.exe`: `StartServiceCtrlDispatcherW`, dispatcher, session host,
  recovery on start
- `zerphyx-cli.exe`: exercises the full command set with no UI

By the end of this phase the product is functionally complete and testable
headless. Everything after is presentation.

Obtaining the code-signing certificate should start **here**, not at
phase 5 — client verification cannot be tested without it.

**Exit:** `zerphyx-cli activate competitive` performs a full transaction
through the service. Killing the service mid-transaction still recovers.

---

## Phase 4 — Qt UI (2–3 weeks)

- `tokens.hpp` — mechanical port of `ui/themes/tokens.py` to `constexpr`
- `stylesheet.cpp` — port of `ui/themes/styles.py`; emits the same QSS
- Components: `buttons`, `cards`, `toggle_switch`, `status`, `log_viewer`
  (`stat_card.py` is empty in v1 — build or drop deliberately)
- Views: `dashboard` (377), `settings` (459), `cleanup` (325),
  `main_window` (660)
- `service_client.cpp` — async Qt wrapper over the pipe, event stream to signals

Optional de-risking step: point the **existing PyQt6 UI** at the pipe first.
It validates the protocol against a known-good UI before rewriting 2,346
lines, and cleanly separates protocol bugs from port bugs.

**Exit:** visual parity with v1. Launches with no UAC prompt.

---

## Phase 5 — Installer + cutover (1 week)

- WiX replaces Inno Setup — Inno cannot cleanly register a service, set
  ACLs, and handle service upgrade/rollback
- Service registration: delayed auto-start, `SERVICE_ERROR_NORMAL`,
  failure actions = restart
- **State migration**: existing `%APPDATA%\Zerphyx\state\session_*.json`
  → `%ProgramData%\Zerphyx\`. Any session still marked `active` is
  recovered on first service start.
- Authenticode signing on all four executables
- Clean-uninstall test: any active optimization must be rolled back by the
  uninstaller before the service is removed

---

## Risks

| Risk | Impact | Mitigation |
|---|---|---|
| **Qt licensing.** Qt 6 open source is LGPLv3 — requires dynamic linking or relinkable objects. (v1 already carries this: PyQt6 is GPL/commercial.) | Legal blocker on a commercial release | Decide before phase 4. Dynamic linking satisfies LGPL; budget for commercial if static linking is wanted. |
| **Code-signing certificate.** Client verification depends on it. EV cert ≈ $300–600/yr with identity validation that can take weeks. | Blocks phase 3 testing and phase 5 entirely | Start acquisition at phase 0. |
| **ETW provider contention.** Another consumer can hold the kernel process provider. | Game detection silently stops | Keep the WMI watcher as a fallback path behind the same `IProcessWatcher` port. |
| **Behavioral drift.** C++ silently diverges from v1 semantics. | Recovery bugs found in production | Phase 0's shared `policy.toml` + ported test suite as the contract. |
| **Scope creep in phase 4.** "While we're rewriting the UI, let's redesign it." | Weeks lost, parity never reached | Phase 4 is a **1:1 port**. Redesign is a separate milestone after cutover. |

---

## What is deliberately *not* in scope

- Plugin system (reserved in `ARCHITECTURE.md`, ships ≥ v2.2)
- Telemetry, performance scoring, cloud sync
- Any new optimization tweak

The rewrite changes *how* Zerphyx works, not *what* it does. Adding
features mid-migration destroys the ability to test v2 against v1.
