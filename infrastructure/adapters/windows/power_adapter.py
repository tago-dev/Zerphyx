"""Adapter Windows para gerenciamento de plano de energia."""

import re
import subprocess
from typing import Optional

from infrastructure.logging_and_config import get_logger
from infrastructure.logging_and_config.settings import (
    POWER_PLAN_HIGH_PERFORMANCE,
    OptimizationResult,
)

_GUID_RE = re.compile(
    r"[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-"
    r"[0-9a-fA-F]{4}-[0-9a-fA-F]{12}"
)


class PowerAdapter:
    """Gerencia troca e restauracao de plano de energia no Windows."""

    def __init__(self) -> None:
        self._logger = get_logger()
        self._original_plan_guid: Optional[str] = None

    @property
    def original_plan_guid(self) -> Optional[str]:
        return self._original_plan_guid

    def get_active_plan(self) -> Optional[str]:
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

    def set_high_performance(self) -> OptimizationResult:
        current = self.get_active_plan()
        if current is None:
            return OptimizationResult(
                success=False,
                action="power_plan_switch",
                message="Failed to read current power plan",
            )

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
                self._logger.error(f"Failed to set power plan: {result.stderr.strip()}")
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

    def restore_original(self) -> OptimizationResult:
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

    def restore_to_plan(self, plan_guid: str) -> OptimizationResult:
        """Restaura para um GUID especifico (usado em recovery)."""
        try:
            result = subprocess.run(
                ["powercfg", "/setactive", plan_guid],
                capture_output=True,
                text=True,
                timeout=10,
            )
            if result.returncode != 0:
                return OptimizationResult(
                    success=False,
                    action="power_plan_recovery_restore",
                    message=f"Failed to restore power plan: {result.stderr.strip()}",
                )
            self._logger.log_restoration("Power Plan (Recovery)", plan_guid)
            return OptimizationResult(
                success=True,
                action="power_plan_recovery_restore",
                message="Power plan restored from recovery snapshot",
                new_value=plan_guid,
            )
        except subprocess.TimeoutExpired:
            return OptimizationResult(
                success=False,
                action="power_plan_recovery_restore",
                message="Power plan recovery restore timed out",
            )
