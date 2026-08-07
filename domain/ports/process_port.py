"""Porta de dominio para operacoes de processo."""

from typing import Any, Protocol

from domain.entities.action_result import OptimizationResult


class ProcessPort(Protocol):
    """Contrato para deteccao de jogo e ajuste de prioridade."""

    @property
    def original_priorities(self) -> dict[int, int]:
        ...

    def find_game_process(self) -> Any | None:
        ...

    def get_game_name(self, process_name: str) -> str:
        ...

    def set_high_priority(self, pid: int) -> OptimizationResult:
        ...

    def restore_priority(self, pid: int) -> OptimizationResult:
        ...

    def restore_all_priorities(self) -> list[OptimizationResult]:
        ...

    def snapshot_priorities(self) -> dict[int, int]:
        ...

    def is_process_alive(self, pid: int) -> bool:
        """True se o PID ainda corresponde a um processo em execucao."""
        ...
