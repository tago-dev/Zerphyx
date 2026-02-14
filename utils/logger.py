"""Zerphyx centralized logging system.

All system modifications are logged with timestamps and original state
to ensure full traceability and safe rollback.
"""

import logging
from pathlib import Path
from typing import Optional

from utils.config import LOG_DATE_FORMAT, LOG_DIR, LOG_FILE, LOG_FORMAT


class ZerphyxLogger:
    """Singleton logger for all Zerphyx operations.

    Writes to both a log file and the console.  Provides dedicated
    helpers for recording system modifications and restorations.
    """

    _instance: Optional["ZerphyxLogger"] = None
    _initialized: bool = False

    def __new__(cls) -> "ZerphyxLogger":
        if cls._instance is None:
            cls._instance = super().__new__(cls)
        return cls._instance

    def __init__(self) -> None:
        if ZerphyxLogger._initialized:
            return
        self._setup_logging()
        ZerphyxLogger._initialized = True

    # ------------------------------------------------------------------
    # Setup
    # ------------------------------------------------------------------
    def _setup_logging(self) -> None:
        """Configure file and console logging handlers."""
        log_path = Path(LOG_DIR)
        log_path.mkdir(exist_ok=True)

        self._logger = logging.getLogger("zerphyx")
        self._logger.setLevel(logging.DEBUG)

        if self._logger.handlers:
            return

        formatter = logging.Formatter(LOG_FORMAT, datefmt=LOG_DATE_FORMAT)

        # File handler — captures everything
        fh = logging.FileHandler(log_path / LOG_FILE, encoding="utf-8")
        fh.setLevel(logging.DEBUG)
        fh.setFormatter(formatter)

        # Console handler — info and above
        ch = logging.StreamHandler()
        ch.setLevel(logging.INFO)
        ch.setFormatter(formatter)

        self._logger.addHandler(fh)
        self._logger.addHandler(ch)

    # ------------------------------------------------------------------
    # Standard log levels
    # ------------------------------------------------------------------
    def debug(self, message: str) -> None:
        """Log a debug-level message."""
        self._logger.debug(message)

    def info(self, message: str) -> None:
        """Log an info-level message."""
        self._logger.info(message)

    def warning(self, message: str) -> None:
        """Log a warning-level message."""
        self._logger.warning(message)

    def error(self, message: str) -> None:
        """Log an error-level message."""
        self._logger.error(message)

    # ------------------------------------------------------------------
    # Modification tracking
    # ------------------------------------------------------------------
    def log_modification(
        self,
        action: str,
        original_value: str,
        new_value: str,
    ) -> None:
        """Log a system modification with before/after values."""
        self._logger.info(
            f"MODIFICATION | {action} | "
            f"Original: {original_value} | "
            f"New: {new_value}"
        )

    def log_restoration(self, action: str, restored_value: str) -> None:
        """Log a system restoration."""
        self._logger.info(
            f"RESTORATION  | {action} | Restored to: {restored_value}"
        )


def get_logger() -> ZerphyxLogger:
    """Return the singleton :class:`ZerphyxLogger` instance."""
    return ZerphyxLogger()
