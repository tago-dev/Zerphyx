"""Administrator privilege management.

Zerphyx requires elevated privileges to modify power plans,
process priorities, and other system-level settings.
"""

import ctypes
import sys

from utils.config import OptimizationResult
from utils.logger import get_logger


class AdminService:
    """Verifies and requests administrator privileges."""

    def __init__(self) -> None:
        self._logger = get_logger()

    # ------------------------------------------------------------------
    # Public API
    # ------------------------------------------------------------------
    def is_admin(self) -> bool:
        """Return ``True`` if running with administrator privileges."""
        try:
            return bool(ctypes.windll.shell32.IsUserAnAdmin())  # type: ignore[attr-defined]
        except (AttributeError, OSError):
            self._logger.error("Failed to check admin privileges")
            return False

    def check_admin(self) -> OptimizationResult:
        """Verify admin privileges and return a structured result."""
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
        """Restart the application requesting UAC elevation."""
        if self.is_admin():
            return

        self._logger.info("Requesting UAC elevation")
        try:
            ctypes.windll.shell32.ShellExecuteW(  # type: ignore[attr-defined]
                None,
                "runas",
                sys.executable,
                " ".join(sys.argv),
                None,
                1,  # SW_SHOWNORMAL
            )
            sys.exit(0)
        except Exception as e:
            self._logger.error(f"Failed to request elevation: {e}")
