# Policy Audit — Phase 0

Provenance audit of every registry tweak Zerphyx v1 applies, against the
project's own rule: *"Never apply undocumented or unsafe tweaks."*

Sources are Microsoft documentation, verified August 2026. Nothing was
changed in this pass — Phase 0 preserves v1 behavior by design, because
behavioral parity is the acceptance bar for the native port (first in C++,
now in Rust --- see `MIGRATION.md`). This document records what needs a
decision **before** the tweak table is locked into `zerphyx-core`.

An addendum from the Rust migration study (November 2026) covers the timer
resolution change, which is not a registry tweak but has the same problem.

The audit is machine-readable: every finding is encoded in
[`policy/policy.toml`](../policy/policy.toml) as `provenance` and
`effect`, and reachable from code via `PolicyTable.undocumented_tweaks`
and `PolicyTable.ineffective_tweaks`.

---

## Summary

Of 9 tweaks (7 fixed-path + 2 per-adapter):

| Finding | Count | Tweaks |
|---|---|---|
| **Verified no-op** | 4 | `SystemResponsiveness`, `GPU Priority`, `Priority`, `SFIO Priority` |
| **Requires reboot** | 1 | `NetworkThrottlingIndex` |
| **Undocumented** | 1 | `TCPNoDelay` |
| **Off-label / risk** | 1 | `Scheduling Category` |
| **Legacy docs only** | 1 | `Win32PrioritySeparation` |
| **Clean** | 1 | `TcpAckFrequency` |

**Roughly half the tweak table does nothing.** That is the headline. It
was not knowable before this audit because the values were untraceable
constants in `settings.py` with no provenance attached.

---

## Verified no-ops

These four are documented by Microsoft *as having no effect*, or as being
overridden. They are not "probably useless" — Microsoft states it directly.

### `SystemResponsiveness = 0`

> "Values below 10 and above 100 are clamped to 20."
> — [MMCSS](https://learn.microsoft.com/en-us/windows/win32/procthread/multimedia-class-scheduler-service)

`0` is below 10, so it is clamped to **20** — which is the Windows
default. The tweak writes a value, and the OS ignores it.

If the intent is to reserve less CPU for background tasks, the minimum
effective value is **10**. Recommendation: change to `10`, or drop.

### `GPU Priority = 8`

> "The range of values is 0-31. **This priority is not yet used.**"

Microsoft states the value is unused. `8` is also already the default for
the Games task. Recommendation: drop.

### `Priority = 6`

> "For tasks with a **Scheduling Category** of High, this value is always
> treated as 2."

v1 also writes `Scheduling Category = High`, so `Priority = 6` is
discarded and treated as `2`. **The two tweaks cancel each other out.**
Recommendation: drop `Priority`, or drop `Scheduling Category` — see below.

### `SFIO Priority = "High"`

> "The scheduled I/O priority. This value can be set to Idle, Low, Normal,
> or High. **This value is not used.**"

Recommendation: drop.

---

## Requires reboot — conflicts with the reversibility promise

### `NetworkThrottlingIndex = 0xFFFFFFFF`

Documented ([Russinovich, *Vista Multimedia Playback and Network
Throughput*](https://learn.microsoft.com/en-us/archive/blogs/markrussinovich/vista-multimedia-playback-and-network-throughput)).
Default is 10; `0xFFFFFFFF` disables MMCSS network throttling entirely.
This one genuinely works.

The problem is the reboot requirement, and it cuts **both ways**:

- Activating Competitive Mode has no network effect until the user reboots
- Deactivating does not restore throttling until the user reboots

So a user who toggles Competitive Mode on and off in a session never sees
the effect in either direction — but their system is left in a modified
state that the UI reports as "restored". That is a reversibility claim the
product cannot currently honor.

Options: (a) drop it, (b) keep it and surface "reboot required" in the UI
and in the journal, (c) keep it out of the toggle and make it an explicit
opt-in system setting. This needs a product decision, not just an
engineering one.

---

## Undocumented

### `TCPNoDelay = 1` at `Tcpip\Parameters\Interfaces\{guid}`

Microsoft documents `TCPNoDelay` in exactly two places, and **neither is
the path v1 writes to**:

- `HKLM\Software\Microsoft\MSMQ\Parameters` — specific to Message Queuing
- A legacy Windows Server 2003 *Core Services* page

There is no documentation for `TCPNoDelay` under
`Tcpip\Parameters\Interfaces`. This is the **only tweak that directly
violates the project's stated principle**, and under the rule as written
in `CONTRIBUTING.md` ("Every entry in the policy table must cite current
Microsoft documentation... Undocumented tweaks are rejected regardless of
measured benefit") it should be dropped.

Recommendation: **drop before the table is locked into the Rust core.**

---

## Off-label — needs a safety decision

### `Scheduling Category = "High"`

Documented and effective, but the documentation says High is
*"designed for Pro Audio tasks"*, and places those threads at priority
**23-26** — *"lower than only certain system-level tasks."*

The default for the Games task is Medium (16-22), which is described as
*"part of the application that is in the foreground"* — i.e. what a game
actually is.

Pushing game threads above most system tasks can degrade OS
responsiveness under load. Given the project's first design priority is
"stability over aggressiveness", this deserves an explicit decision rather
than inheritance from v1.

---

## Legacy documentation only

### `Win32PrioritySeparation = 38`

`38 = 0x26`: short quantum, variable, 3:1 foreground boost. The encoding
is documented, but only in
[Windows Server 2003 material](https://learn.microsoft.com/en-us/previous-versions/windows/it-pro/windows-server-2003/cc976120(v=technet.10)).
No current Windows 10/11 documentation exists. The key is still honored by
the scheduler.

Recommendation: acceptable to keep, flagged as `legacy-documented`.
Confirm before locking into the Rust policy table.

---

## Clean

### `TcpAckFrequency = 1`

Documented at exactly the path v1 uses, in current Microsoft
troubleshooting material:
[*New registry entry for controlling TCP ACK*](https://learn.microsoft.com/en-us/troubleshoot/windows-server/networking/registry-entry-control-tcp-acknowledgment-behavior).
`REG_DWORD`, valid range 0-255, default 2. With `1`, every packet is
acknowledged immediately.

Microsoft's own caveat is worth carrying into the UI: *"does not recommend
changing the default value without careful study of the environment."*

---

## Recommended actions

If every recommendation above were applied, the table would go from 9
tweaks to 4 — and lose nothing that currently works:

| Tweak | Action |
|---|---|
| `SystemResponsiveness` | change `0` → `10`, or drop |
| `GPU Priority` | drop (unused per MS) |
| `Priority` | drop (overridden to 2) |
| `SFIO Priority` | drop (unused per MS) |
| `TCPNoDelay` | drop (undocumented at this path) |
| `NetworkThrottlingIndex` | product decision — reboot semantics |
| `Scheduling Category` | safety decision — off-label High |
| `Win32PrioritySeparation` | keep, flagged legacy |
| `TcpAckFrequency` | keep |

This is a smaller, honest tweak table — which is precisely what the
project's stated principles ask for. A tool that advertises "no
undocumented tweaks" and "transparency over gimmicks" should not ship four
registry writes that Microsoft documents as having no effect.

**These changes are deliberately not applied yet.** The native port (C++,
now Rust) reproduces v1 behavior and validates against the existing test
suites; changing the tweak table at the same time would make any behavioral
difference impossible to attribute. Apply them as a separate, explicit
change --- after cutover, unless the decisions are made before phase R1
locks the table into the Rust core.

---

## Addendum — timer resolution (November 2026)

Every profile in v1 enables `high_resolution_timer`, which calls
`timeBeginPeriod(1)` in the Zerphyx process. The v2 adapter (C++, now
Rust) calls the same documented API from the service, not `NtSetTimerResolution`.

Microsoft's documentation for
[`timeBeginPeriod`](https://learn.microsoft.com/en-us/windows/win32/api/timeapi/nf-timeapi-timebeginperiod)
states that, starting with Windows 10 version 2004, the call no longer
changes the global timer resolution: it applies to the process that made the
request, and processes that did not request a higher resolution get no
guarantee. Windows 11 adds that the request may be ignored for a process
whose windows are minimized or fully hidden --- which is the normal state of
Zerphyx, running in the tray.

Consequences:

- In v1 the change raises the timer resolution of Zerphyx itself, not of the
  game. Against the stated purpose, it is a **verified no-op** on every
  Windows version Zerphyx supports (Windows 10 21H2+).
- Moving the call into the service, as v2 does, does not change this: the
  service is another process.
- The game can request its own resolution, and most engines already do.

| Change | Finding | Action |
|---|---|---|
| Timer resolution (`high_resolution_timer`) | no-op for the game since Windows 10 2004 | product decision --- drop, or keep only with a documented system-wide mechanism; do not market it as a latency improvement |

Like the registry findings, this is recorded and **not** applied during the
port. The Rust `TimerResolution` adapter is ported for parity, and the UI
should stop presenting it as an optimization once the decision is made.
