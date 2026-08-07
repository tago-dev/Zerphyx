"""Porta de dominio para controle de resolucao de timer."""

from typing import Protocol

from domain.entities.action_result import OptimizationResult


class TimerPort(Protocol):
    """Contrato para ajuste e restauracao da resolucao do timer do sistema."""

    def set_high_resolution(self) -> OptimizationResult:
        ...

    def restore_resolution(self) -> OptimizationResult:
        ...
