"""Sistema de logging centralizado do Zerphyx."""

import logging
from pathlib import Path
from typing import Optional

from infrastructure.logging_and_config.settings import (
    LOG_DATE_FORMAT,
    LOG_DIR,
    LOG_FILE,
    LOG_FORMAT,
)


class ZerphyxLogger:
    """Singleton de logging para toda a aplicacao."""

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

    def _setup_logging(self) -> None:
        log_path = Path(LOG_DIR)
        log_path.mkdir(exist_ok=True)

        self._logger = logging.getLogger("zerphyx")
        self._logger.setLevel(logging.DEBUG)

        if self._logger.handlers:
            return

        formatter = logging.Formatter(LOG_FORMAT, datefmt=LOG_DATE_FORMAT)

        file_handler = logging.FileHandler(log_path / LOG_FILE, encoding="utf-8")
        file_handler.setLevel(logging.DEBUG)
        file_handler.setFormatter(formatter)

        console_handler = logging.StreamHandler()
        console_handler.setLevel(logging.INFO)
        console_handler.setFormatter(formatter)

        self._logger.addHandler(file_handler)
        self._logger.addHandler(console_handler)

    def debug(self, message: str) -> None:
        self._logger.debug(message)

    def info(self, message: str) -> None:
        self._logger.info(message)

    def warning(self, message: str) -> None:
        self._logger.warning(message)

    def error(self, message: str) -> None:
        self._logger.error(message)

    def log_modification(self, action: str, original_value: str, new_value: str) -> None:
        self._logger.info(
            f"MODIFICATION | {action} | Original: {original_value} | New: {new_value}"
        )

    def log_restoration(self, action: str, restored_value: str) -> None:
        self._logger.info(f"RESTORATION  | {action} | Restored to: {restored_value}")


def get_logger() -> ZerphyxLogger:
    """Retorna a instancia singleton de logger."""
    return ZerphyxLogger()
