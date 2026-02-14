"""Zerphyx configuration constants and shared data structures."""

from dataclasses import dataclass
from typing import Any


# ---------------------------------------------------------------------------
# Application
# ---------------------------------------------------------------------------
APP_NAME = "Zerphyx"
APP_VERSION = "0.1.0"
APP_TAGLINE = "Domine cada frame."

# ---------------------------------------------------------------------------
# Game Processes
# ---------------------------------------------------------------------------
GAME_PROCESSES: dict[str, str] = {
    "Counter-Strike 2": "cs2.exe",
    "Valorant": "VALORANT-Win64-Shipping.exe",
}

# ---------------------------------------------------------------------------
# Power Plan GUIDs
# ---------------------------------------------------------------------------
POWER_PLAN_HIGH_PERFORMANCE = "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c"

# ---------------------------------------------------------------------------
# Critical Services — must NEVER be disabled
# ---------------------------------------------------------------------------
CRITICAL_SERVICES: frozenset[str] = frozenset({
    # Windows essentials
    "wuauserv",
    "WinDefend",
    "BFE",
    "MpsSvc",
    "RpcSs",
    "EventLog",
    "Dhcp",
    "Dnscache",
    "LanmanWorkstation",
    "nsi",
    # Anti-cheat (game integrity)
    "vgc",
    "vgk",
    "EasyAntiCheat",
    "BEService",
    "faceit",
})

# ---------------------------------------------------------------------------
# Logging
# ---------------------------------------------------------------------------
LOG_DIR = "logs"
LOG_FILE = "zerphyx.log"
LOG_FORMAT = "%(asctime)s | %(levelname)-8s | %(name)s | %(message)s"
LOG_DATE_FORMAT = "%Y-%m-%d %H:%M:%S"


# ---------------------------------------------------------------------------
# Shared Data Structures
# ---------------------------------------------------------------------------
@dataclass
class OptimizationResult:
    """Structured result returned by every service operation."""

    success: bool
    action: str
    message: str
    original_value: Any = None
    new_value: Any = None

    def __str__(self) -> str:
        status = "OK" if self.success else "FAIL"
        return f"[{status}] {self.action}: {self.message}"
