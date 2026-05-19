"""Logging e configuracao compartilhada."""

from .logger import ZerphyxLogger, get_logger
from .session_store import SessionStore
from .profile_store import GameProfileStore
from .settings import (
    APP_NAME,
    APP_TAGLINE,
    APP_VERSION,
    COMPETITIVE_TUNABLE_SERVICES,
    CRITICAL_SERVICES,
    GAME_PROCESSES,
    LOG_DATE_FORMAT,
    LOG_DIR,
    LOG_FILE,
    LOG_FORMAT,
    POWER_PLAN_HIGH_PERFORMANCE,
    OptimizationResult,
    REGISTRY_TWEAKS,
    get_app_data_dir,
    get_log_dir,
    get_state_dir,
)

__all__ = [
    "APP_NAME",
    "APP_TAGLINE",
    "APP_VERSION",
    "COMPETITIVE_TUNABLE_SERVICES",
    "CRITICAL_SERVICES",
    "GAME_PROCESSES",
    "LOG_DATE_FORMAT",
    "LOG_DIR",
    "LOG_FILE",
    "LOG_FORMAT",
    "POWER_PLAN_HIGH_PERFORMANCE",
    "OptimizationResult",
    "REGISTRY_TWEAKS",
    "ZerphyxLogger",
    "get_logger",
    "SessionStore",
    "GameProfileStore",
    "get_app_data_dir",
    "get_log_dir",
    "get_state_dir",
]
