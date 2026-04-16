"""Configuracoes e estruturas compartilhadas da aplicacao."""

import os
from dataclasses import dataclass
from pathlib import Path
from typing import Any


APP_NAME = "Zerphyx"
APP_VERSION = "0.1.0"
APP_TAGLINE = "Domine cada frame."

GAME_PROCESSES: dict[str, str] = {
    "Counter-Strike 2": "cs2.exe",
    "Valorant": "VALORANT-Win64-Shipping.exe",
    "Fortnite": "FortniteClient-Win64-Shipping.exe",
    "Apex Legends": "r5apex.exe",
    "League of Legends": "League of Legends.exe",
    "Rainbow Six Siege": "RainbowSix.exe",
    "Overwatch 2": "Overwatch.exe",
    "Call of Duty: Warzone": "cod.exe",
    "Rocket League": "RocketLeague.exe",
    "PUBG": "TslGame.exe",
    "Minecraft": "javaw.exe",
    "Rust": "RustClient.exe",
    "Escape from Tarkov": "EscapeFromTarkov.exe",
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
_MULTIMEDIA_PROFILE = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile"
_GAMES_PROFILE = _MULTIMEDIA_PROFILE + r"\Tasks\Games"

REGISTRY_TWEAKS: tuple[tuple[str, str, str, int | str, str], ...] = (
    (
        "HKEY_LOCAL_MACHINE",
        _MULTIMEDIA_PROFILE,
        "NetworkThrottlingIndex",
        0xFFFFFFFF,
        "REG_DWORD",
    ),
    (
        "HKEY_LOCAL_MACHINE",
        _MULTIMEDIA_PROFILE,
        "SystemResponsiveness",
        0,
        "REG_DWORD",
    ),
    (
        "HKEY_LOCAL_MACHINE",
        _GAMES_PROFILE,
        "GPU Priority",
        8,
        "REG_DWORD",
    ),
    (
        "HKEY_LOCAL_MACHINE",
        _GAMES_PROFILE,
        "Priority",
        6,
        "REG_DWORD",
    ),
    (
        "HKEY_LOCAL_MACHINE",
        _GAMES_PROFILE,
        "Scheduling Category",
        "High",
        "REG_SZ",
    ),
    (
        "HKEY_LOCAL_MACHINE",
        _GAMES_PROFILE,
        "SFIO Priority",
        "High",
        "REG_SZ",
    ),
    (
        "HKEY_LOCAL_MACHINE",
        r"SYSTEM\CurrentControlSet\Control\PriorityControl",
        "Win32PrioritySeparation",
        38,
        "REG_DWORD",
    ),
)

LOG_DIR = "logs"
LOG_FILE = "zerphyx.log"
LOG_FORMAT = "%(asctime)s | %(levelname)-8s | %(name)s | %(message)s"
LOG_DATE_FORMAT = "%Y-%m-%d %H:%M:%S"


def get_app_data_dir() -> Path:
    """Retorna a pasta base de dados da aplicacao.

    No Windows: %APPDATA%/Zerphyx. Em outros sistemas (ou quando APPDATA
    nao esta definido): ~/.zerphyx.
    """
    appdata = os.environ.get("APPDATA")
    if appdata:
        base = Path(appdata) / APP_NAME
    else:
        base = Path.home() / f".{APP_NAME.lower()}"
    base.mkdir(parents=True, exist_ok=True)
    return base


def get_state_dir() -> Path:
    path = get_app_data_dir() / "state"
    path.mkdir(parents=True, exist_ok=True)
    return path


def get_log_dir() -> Path:
    path = get_app_data_dir() / LOG_DIR
    path.mkdir(parents=True, exist_ok=True)
    return path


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
