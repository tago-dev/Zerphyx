"""Game process detection and priority orchestration.

This core module coordinates between game detection and the
process service layer.  It does NOT call OS APIs directly.
"""

from typing import Optional

from services.process_service import ProcessService
from utils.config import OptimizationResult
from utils.logger import get_logger


class ProcessManager:
    """Orchestrates game detection and process priority optimization."""

    def __init__(self, process_service: ProcessService) -> None:
        self._service = process_service
        self._logger = get_logger()
        self._optimized_pid: Optional[int] = None
        self._optimized_game: Optional[str] = None

    # ------------------------------------------------------------------
    # Properties
    # ------------------------------------------------------------------
    @property
    def optimized_pid(self) -> Optional[int]:
        """PID of the currently optimized game process."""
        return self._optimized_pid

    @property
    def optimized_game(self) -> Optional[str]:
        """Friendly name of the currently optimized game."""
        return self._optimized_game

    # ------------------------------------------------------------------
    # Public API
    # ------------------------------------------------------------------
    def detect_and_optimize(self) -> OptimizationResult:
        """Find a running game and raise its priority.

        If no game is running the operation succeeds silently — the user
        can launch the game later and re-activate.
        """
        proc = self._service.find_game_process()

        if proc is None:
            self._logger.info("No game process detected")
            return OptimizationResult(
                success=True,
                action="game_detection",
                message="No game process detected. Priority optimization skipped.",
            )

        game_name = self._service.get_game_name(proc.name())
        self._logger.info(f"Detected {game_name} — optimizing priority")

        result = self._service.set_high_priority(proc.pid)

        if result.success:
            self._optimized_pid = proc.pid
            self._optimized_game = game_name

        return result

    def restore(self) -> OptimizationResult:
        """Restore all process priorities modified by this manager."""
        if not self._service.original_priorities:
            self._optimized_pid = None
            self._optimized_game = None
            return OptimizationResult(
                success=True,
                action="priority_restore",
                message="No process priority to restore",
            )

        results = self._service.restore_all_priorities()
        self._optimized_pid = None
        self._optimized_game = None

        failed = [r for r in results if not r.success]
        if failed:
            restored = len(results) - len(failed)
            return OptimizationResult(
                success=False,
                action="priority_restore",
                message=(
                    f"Partially restored process priorities "
                    f"({restored}/{len(results)} restored)"
                ),
            )

        return OptimizationResult(
            success=True,
            action="priority_restore",
            message="All process priorities restored",
        )
