"""Adapter Windows para privilegios de administrador."""

import ctypes
import sys

from infrastructure.logging_and_config import get_logger
from infrastructure.logging_and_config.settings import OptimizationResult


class AdminAdapter:
    """Implementa verificacao e elevacao de privilegios no Windows."""

    def __init__(self) -> None:
        self._logger = get_logger()

    def is_admin(self) -> bool:
        try:
            return bool(ctypes.windll.shell32.IsUserAnAdmin())  # type: ignore[attr-defined]
        except (AttributeError, OSError):
            self._logger.error("Failed to check admin privileges")
            return False

    def check_admin(self) -> OptimizationResult:
        if self.is_admin():
            self._logger.info("Admin privileges confirmed")
            return OptimizationResult(
                success=True,
                action="admin_check",
                message="Running with administrator privileges",
            )

        self._logger.warning("Application is NOT running as administrator")
        return OptimizationResult(
            success=False,
            action="admin_check",
            message="Administrator privileges required. Please restart as admin.",
        )

    def request_elevation(self) -> None:
        if self.is_admin():
            return

        self._logger.info("Requesting UAC elevation")
        try:
            import os
            ctypes.windll.shell32.ShellExecuteW(  # type: ignore[attr-defined]
                None,
                "runas",
                sys.executable,
                " ".join(sys.argv),
                os.getcwd(),
                1,
            )
            sys.exit(0)
        except Exception as exc:
            self._logger.error(f"Failed to request elevation: {exc}")
