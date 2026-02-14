"""Zerphyx main optimizer — competitive mode orchestration.

This is the central piece of the core layer.  It coordinates admin
checks, power plan switching, and process priority optimization
while keeping full state for safe rollback.
"""

from dataclasses import dataclass, field
from typing import List, Optional

from core.process_manager import ProcessManager
from services.admin_service import AdminService
from services.power_manager import PowerManager
from services.process_service import ProcessService
from utils.config import OptimizationResult
from utils.logger import get_logger


@dataclass
class OptimizationState:
    """Snapshot of everything the optimizer has changed."""

    is_competitive_mode: bool = False
    original_power_plan: Optional[str] = None
    optimized_process_pid: Optional[int] = None
    modifications: List[OptimizationResult] = field(default_factory=list)


class ZerphyxOptimizer:
    """Main orchestrator for Zerphyx competitive-mode optimizations.

    Activation sequence:
        1. Validate administrator privileges
        2. Switch to High Performance power plan
        3. Detect running game and raise its priority

    Deactivation restores every modification in reverse order.
    """

    def __init__(self) -> None:
        self._logger = get_logger()
        self._state = OptimizationState()

        # Services (OS interaction)
        self._admin_service = AdminService()
        self._power_manager = PowerManager()
        self._process_service = ProcessService()

        # Core managers (orchestration)
        self._process_manager = ProcessManager(self._process_service)

    # ------------------------------------------------------------------
    # Read-only properties
    # ------------------------------------------------------------------
    @property
    def state(self) -> OptimizationState:
        """Current optimization state."""
        return self._state

    @property
    def is_competitive_mode(self) -> bool:
        """Whether competitive mode is currently active."""
        return self._state.is_competitive_mode

    # ------------------------------------------------------------------
    # Environment validation
    # ------------------------------------------------------------------
    def validate_environment(self) -> OptimizationResult:
        """Check that the runtime environment supports optimization."""
        admin_result = self._admin_service.check_admin()
        if not admin_result.success:
            return admin_result

        self._logger.info("Environment validation passed")
        return OptimizationResult(
            success=True,
            action="environment_check",
            message="Environment ready for optimization",
        )

    # ------------------------------------------------------------------
    # Competitive mode
    # ------------------------------------------------------------------
    def activate_competitive_mode(self) -> List[OptimizationResult]:
        """Activate competitive mode.

        Returns a list of :class:`OptimizationResult` — one per step.
        Partial failures do **not** abort the remaining steps; the caller
        can inspect each result individually.
        """
        results: List[OptimizationResult] = []

        if self._state.is_competitive_mode:
            results.append(
                OptimizationResult(
                    success=False,
                    action="competitive_mode",
                    message="Competitive mode is already active",
                )
            )
            return results

        self._logger.info("=" * 50)
        self._logger.info("ACTIVATING COMPETITIVE MODE")
        self._logger.info("=" * 50)

        # 1 — Admin check
        env_result = self.validate_environment()
        results.append(env_result)
        if not env_result.success:
            self._logger.error("Environment validation failed — aborting")
            return results

        # 2 — Power plan
        power_result = self._power_manager.set_high_performance()
        results.append(power_result)
        if power_result.success:
            self._state.original_power_plan = self._power_manager.original_plan_guid
        else:
            self._logger.warning(
                "Power plan switch failed — continuing with remaining steps"
            )

        # 3 — Game process priority
        process_result = self._process_manager.detect_and_optimize()
        results.append(process_result)
        if self._process_manager.optimized_pid:
            self._state.optimized_process_pid = self._process_manager.optimized_pid

        # Finalize state
        self._state.is_competitive_mode = True
        self._state.modifications.extend(results)

        ok = sum(1 for r in results if r.success)
        self._logger.info(
            f"Competitive Mode ACTIVE  ({ok}/{len(results)} operations succeeded)"
        )
        return results

    def deactivate_competitive_mode(self) -> List[OptimizationResult]:
        """Deactivate competitive mode and restore all changes.

        Returns a list of :class:`OptimizationResult` — one per step.
        """
        results: List[OptimizationResult] = []

        if not self._state.is_competitive_mode:
            results.append(
                OptimizationResult(
                    success=False,
                    action="competitive_mode",
                    message="Competitive mode is not active",
                )
            )
            return results

        self._logger.info("=" * 50)
        self._logger.info("DEACTIVATING COMPETITIVE MODE")
        self._logger.info("=" * 50)

        # 1 — Restore power plan
        power_result = self._power_manager.restore_original()
        results.append(power_result)

        # 2 — Restore process priorities
        process_result = self._process_manager.restore()
        results.append(process_result)

        # Clear state
        self._state = OptimizationState()

        ok = sum(1 for r in results if r.success)
        self._logger.info(
            f"Competitive Mode DEACTIVATED  "
            f"({ok}/{len(results)} restorations succeeded)"
        )
        return results

    # ------------------------------------------------------------------
    # Utility
    # ------------------------------------------------------------------
    def detect_game(self) -> OptimizationResult:
        """Check whether a supported game is currently running."""
        proc = self._process_service.find_game_process()

        if proc is None:
            return OptimizationResult(
                success=True,
                action="game_detection",
                message="No supported game detected",
            )

        game_name = self._process_service.get_game_name(proc.name())
        return OptimizationResult(
            success=True,
            action="game_detection",
            message=f"{game_name} detected (PID: {proc.pid})",
            new_value=game_name,
        )
