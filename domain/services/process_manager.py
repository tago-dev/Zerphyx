"""Coordenacao de deteccao de jogo e prioridade de processo."""

from typing import Optional

from domain.ports import ProcessPort
from domain.ports.logger_port import LoggerPort, NullLogger
from domain.entities.action_result import OptimizationResult


class ProcessManager:
    """Orquestra deteccao de jogo e otimizacao de prioridade."""

    def __init__(
        self,
        process_service: ProcessPort,
        logger: LoggerPort | None = None,
    ) -> None:
        self._service = process_service
        self._logger = logger or NullLogger()
        self._optimized_pid: Optional[int] = None
        self._optimized_game: Optional[str] = None

    @property
    def optimized_pid(self) -> Optional[int]:
        return self._optimized_pid

    @property
    def optimized_game(self) -> Optional[str]:
        return self._optimized_game

    def detect_and_optimize(self) -> OptimizationResult:
        proc = self._service.find_game_process()

        if proc is None:
            self._logger.info("No game process detected")
            return OptimizationResult(
                success=True,
                action="game_detection",
                message="No game process detected. Priority optimization skipped.",
            )

        game_name = self._service.get_game_name(proc.name())
        self._logger.info(f"Detected {game_name} - optimizing priority")

        result = self._service.set_high_priority(proc.pid)

        if result.success:
            self._optimized_pid = proc.pid
            self._optimized_game = game_name

        return result

    def restore(self) -> OptimizationResult:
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
