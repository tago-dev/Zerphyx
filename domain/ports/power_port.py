"""Porta de dominio para gerenciamento de energia."""

from typing import Protocol

from infrastructure.logging_and_config.settings import OptimizationResult


class PowerPort(Protocol):
    """Contrato para alteracao e restauracao de plano de energia."""

    @property
    def original_plan_guid(self) -> str | None:
        ...

    def get_active_plan(self) -> str | None:
        ...

    def set_high_performance(self) -> OptimizationResult:
        ...

    def restore_original(self) -> OptimizationResult:
        ...
