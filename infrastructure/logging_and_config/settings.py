"""Configuracoes e estruturas compartilhadas da aplicacao."""

from dataclasses import dataclass
from typing import Any


APP_NAME = "Zerphyx"
APP_VERSION = "0.1.0"
APP_TAGLINE = "Domine cada frame."

GAME_PROCESSES: dict[str, str] = {
    "Counter-Strike 2": "cs2.exe",
    "Valorant": "VALORANT-Win64-Shipping.exe",
}

POWER_PLAN_HIGH_PERFORMANCE = "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c"

CRITICAL_SERVICES: frozenset[str] = frozenset(
    {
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
        "vgc",
        "vgk",
        "EasyAntiCheat",
        "BEService",
        "faceit",
    }
)

# Servicos nao-criticos elegiveis para perfil competitivo.
COMPETITIVE_TUNABLE_SERVICES: tuple[str, ...] = (
    "SysMain",
    "WSearch",
    "DiagTrack",
    "MapsBroker",
)

# Tweaks documentados e reversiveis para perfil competitivo.
# Formato: (hive, sub_key, value_name, value, value_type)
REGISTRY_TWEAKS: tuple[tuple[str, str, str, int, str], ...] = (
    (
        "HKEY_LOCAL_MACHINE",
        r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile",
        "NetworkThrottlingIndex",
        0xFFFFFFFF,
        "REG_DWORD",
    ),
    (
        "HKEY_LOCAL_MACHINE",
        r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile",
        "SystemResponsiveness",
        0,
        "REG_DWORD",
    ),
)

LOG_DIR = "logs"
LOG_FILE = "zerphyx.log"
LOG_FORMAT = "%(asctime)s | %(levelname)-8s | %(name)s | %(message)s"
LOG_DATE_FORMAT = "%Y-%m-%d %H:%M:%S"


@dataclass
class OptimizationResult:
    """Resultado estruturado de cada operacao."""

    success: bool
    action: str
    message: str
    original_value: Any = None
    new_value: Any = None

    def __str__(self) -> str:
        status = "OK" if self.success else "FAIL"
        return f"[{status}] {self.action}: {self.message}"
