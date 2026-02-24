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

    def _is_effective_optimization(self, result: OptimizationResult) -> bool:
        """Return ``True`` when a result represents an applied optimization."""
        if not result.success:
            return False

        if result.action == "power_plan_switch":
            return result.original_value != result.new_value

        if result.action == "process_priority":
            return result.original_value != result.new_value

        return False

    def _has_restorable_state(self) -> bool:
        """Return ``True`` if services still hold restorable state."""
        return bool(
            self._power_manager.original_plan_guid
            or self._process_service.original_priorities
        )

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

        applied_changes: List[OptimizationResult] = []

        # 2 — Power plan
        power_result = self._power_manager.set_high_performance()
        results.append(power_result)
        if self._is_effective_optimization(power_result):
            self._state.original_power_plan = self._power_manager.original_plan_guid
            applied_changes.append(power_result)
        else:
            self._state.original_power_plan = None
            if not power_result.success:
                self._logger.warning(
                    "Power plan switch failed — continuing with remaining steps"
                )
            else:
                self._logger.info("Power plan already optimal — no switch required")

        # 3 — Game process priority
        process_result = self._process_manager.detect_and_optimize()
        results.append(process_result)
        if (
            self._is_effective_optimization(process_result)
            and self._process_manager.optimized_pid
        ):
            self._state.optimized_process_pid = self._process_manager.optimized_pid
            applied_changes.append(process_result)
        else:
            self._state.optimized_process_pid = None

        # Finalize state
        self._state.is_competitive_mode = bool(applied_changes)
        self._state.modifications.extend(applied_changes)

        ok = sum(1 for r in results if r.success)
        if self._state.is_competitive_mode:
            self._logger.info(
                f"Competitive Mode ACTIVE  ({ok}/{len(results)} operations succeeded)"
            )
        else:
            self._logger.info(
                "Competitive Mode NOT activated — no effective optimizations were applied"
            )
        return results

    def deactivate_competitive_mode(self) -> List[OptimizationResult]:
        """Deactivate competitive mode and restore all changes.

        Returns a list of :class:`OptimizationResult` — one per step.
        """
        results: List[OptimizationResult] = []

        if not self._state.is_competitive_mode and not self._has_restorable_state():
            results.append(
                OptimizationResult(
                    success=True,
                    action="competitive_mode",
                    message="Competitive mode already inactive. Nothing to restore.",
                    new_value="noop",
                )
            )
            return results

        self._logger.info("=" * 50)
        self._logger.info("DEACTIVATING COMPETITIVE MODE")
        self._logger.info("=" * 50)

        attempted_restores = 0
        failed_restores = 0

        # 1 — Restore power plan
        if self._power_manager.original_plan_guid:
            attempted_restores += 1
            power_result = self._power_manager.restore_original()
        else:
            power_result = OptimizationResult(
                success=True,
                action="power_plan_restore",
                message="No power plan changes to restore",
            )
        results.append(power_result)
        if not power_result.success:
            failed_restores += 1

        # 2 — Restore process priorities
        if self._process_service.original_priorities:
            attempted_restores += 1
            process_result = self._process_manager.restore()
        else:
            process_result = OptimizationResult(
                success=True,
                action="priority_restore",
                message="No process priorities to restore",
            )
        results.append(process_result)
        if not process_result.success:
            failed_restores += 1

        if attempted_restores == 0:
            summary = OptimizationResult(
                success=True,
                action="competitive_mode_restore_summary",
                message="No changes detected. Nothing required restoration.",
                new_value="noop",
            )
        elif failed_restores == 0:
            summary = OptimizationResult(
                success=True,
                action="competitive_mode_restore_summary",
                message="Restoration completed successfully.",
                new_value="complete",
            )
        elif failed_restores < attempted_restores:
            summary = OptimizationResult(
                success=False,
                action="competitive_mode_restore_summary",
                message=(
                    "Restoration partially completed. "
                    "Some changes could not be reverted."
                ),
                new_value="partial",
            )
        else:
            summary = OptimizationResult(
                success=False,
                action="competitive_mode_restore_summary",
                message="Restoration failed. Manual verification is required.",
                new_value="failed",
            )
        results.append(summary)

        # Clear state
        self._state = OptimizationState()

        if summary.new_value == "complete":
            self._logger.info("Competitive Mode DEACTIVATED (restoration complete)")
        elif summary.new_value == "partial":
            self._logger.warning("Competitive Mode DEACTIVATED (restoration partial)")
        elif summary.new_value == "failed":
            self._logger.error("Competitive Mode DEACTIVATED (restoration failed)")
        else:
            self._logger.info("Competitive Mode DEACTIVATED (no changes to restore)")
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
