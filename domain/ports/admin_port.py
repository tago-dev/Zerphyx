"""Porta de dominio para operacoes de administracao."""

from typing import Protocol

from domain.entities.action_result import OptimizationResult


class AdminPort(Protocol):
    """Contrato para verificacao e elevacao de privilegios."""

    def is_admin(self) -> bool:
        ...

    def check_admin(self) -> OptimizationResult:
        ...

    def request_elevation(self) -> None:
        ...
