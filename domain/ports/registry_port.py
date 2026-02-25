"""Porta de dominio para operacoes de registro."""

from typing import Protocol

from infrastructure.logging_and_config.settings import OptimizationResult


class RegistryPort(Protocol):
    """Contrato para aplicar/restaurar alteracoes de registro."""

    def apply_competitive_tweaks(self) -> list[OptimizationResult]:
        ...

    def restore_defaults(self) -> list[OptimizationResult]:
        ...

    def snapshot_state(self) -> dict[str, object]:
        ...

    def restore_from_snapshot(
        self, snapshot: dict[str, object]
    ) -> list[OptimizationResult]:
        ...
