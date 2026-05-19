"""Porta de dominio para gerenciamento de servicos do sistema."""

from typing import Protocol

from infrastructure.logging_and_config.settings import OptimizationResult


class ServicePort(Protocol):
    """Contrato para ajustes de servicos no modo competitivo."""

    def apply_competitive_profile(
        self, services_to_disable: list[str] | None = None
    ) -> list[OptimizationResult]:
        ...

    def restore_defaults(self) -> list[OptimizationResult]:
        ...

    def snapshot_state(self) -> dict[str, object]:
        ...

    def restore_from_snapshot(
        self, snapshot: dict[str, object]
    ) -> list[OptimizationResult]:
        ...
