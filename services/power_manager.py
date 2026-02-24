"""Windows power plan management.

Uses the ``powercfg`` CLI to read and switch power plans.
Stores the original plan GUID for safe restoration.
"""

import re
import subprocess
from typing import Optional

from utils.config import POWER_PLAN_HIGH_PERFORMANCE, OptimizationResult
from utils.logger import get_logger

_GUID_RE = re.compile(
    r"[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-"
    r"[0-9a-fA-F]{4}-[0-9a-fA-F]{12}"
)


class PowerManager:
    """Manages Windows power plan switching and restoration."""

    def __init__(self) -> None:
        self._logger = get_logger()
        self._original_plan_guid: Optional[str] = None

    @property
    def original_plan_guid(self) -> Optional[str]:
        """GUID of the power plan that was active before optimization."""
        return self._original_plan_guid

    # ------------------------------------------------------------------
    # Read
    # ------------------------------------------------------------------
    def get_active_plan(self) -> Optional[str]:
        """Return the GUID of the currently active power plan."""
        try:
            result = subprocess.run(
                ["powercfg", "/getactivescheme"],
                capture_output=True,
                text=True,
                timeout=10,
            )

            if result.returncode != 0:
                self._logger.error(f"powercfg failed: {result.stderr.strip()}")
                return None

            match = _GUID_RE.search(result.stdout)
            if match:
                guid = match.group(0)
                self._logger.debug(f"Active power plan GUID: {guid}")
                return guid

            self._logger.error("Could not parse power plan GUID from output")
            return None

        except subprocess.TimeoutExpired:
            self._logger.error("powercfg command timed out")
            return None
        except FileNotFoundError:
            self._logger.error("powercfg executable not found")
            return None

    # ------------------------------------------------------------------
    # Write
    # ------------------------------------------------------------------
    def set_high_performance(self) -> OptimizationResult:
        """Switch to the High Performance power plan."""
        current = self.get_active_plan()

        if current is None:
            return OptimizationResult(
                success=False,
                action="power_plan_switch",
                message="Failed to read current power plan",
            )

        # Already on High Performance
        if current.lower() == POWER_PLAN_HIGH_PERFORMANCE.lower():
            self._logger.info("Already on High Performance plan")
            self._original_plan_guid = None
            return OptimizationResult(
                success=True,
                action="power_plan_switch",
                message="Already using High Performance power plan",
                original_value=current,
                new_value=current,
            )

        self._original_plan_guid = current

        try:
            result = subprocess.run(
                ["powercfg", "/setactive", POWER_PLAN_HIGH_PERFORMANCE],
                capture_output=True,
                text=True,
                timeout=10,
            )

            if result.returncode != 0:
                self._logger.error(
                    f"Failed to set power plan: {result.stderr.strip()}"
                )
                self._original_plan_guid = None
                return OptimizationResult(
                    success=False,
                    action="power_plan_switch",
                    message=f"Failed to switch power plan: {result.stderr.strip()}",
                    original_value=current,
                )

            self._logger.log_modification(
                "Power Plan", current, POWER_PLAN_HIGH_PERFORMANCE
            )

            return OptimizationResult(
                success=True,
                action="power_plan_switch",
                message="Switched to High Performance power plan",
                original_value=current,
                new_value=POWER_PLAN_HIGH_PERFORMANCE,
            )

        except subprocess.TimeoutExpired:
            return OptimizationResult(
                success=False,
                action="power_plan_switch",
                message="Power plan switch timed out",
                original_value=current,
            )

    # ------------------------------------------------------------------
    # Restore
    # ------------------------------------------------------------------
    def restore_original(self) -> OptimizationResult:
        """Restore the power plan that was active before optimization."""
        if self._original_plan_guid is None:
            return OptimizationResult(
                success=True,
                action="power_plan_restore",
                message="No original power plan stored. Nothing to restore.",
            )

        try:
            result = subprocess.run(
                ["powercfg", "/setactive", self._original_plan_guid],
                capture_output=True,
                text=True,
                timeout=10,
            )

            if result.returncode != 0:
                self._logger.error(
                    f"Failed to restore power plan: {result.stderr.strip()}"
                )
                return OptimizationResult(
                    success=False,
                    action="power_plan_restore",
                    message=f"Failed to restore power plan: {result.stderr.strip()}",
                )

            self._logger.log_restoration("Power Plan", self._original_plan_guid)

            restored_guid = self._original_plan_guid
            self._original_plan_guid = None

            return OptimizationResult(
                success=True,
                action="power_plan_restore",
                message="Original power plan restored",
                original_value=POWER_PLAN_HIGH_PERFORMANCE,
                new_value=restored_guid,
            )

        except subprocess.TimeoutExpired:
            return OptimizationResult(
                success=False,
                action="power_plan_restore",
                message="Power plan restore timed out",
            )
