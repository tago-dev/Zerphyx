"""Porta de domínio para gerenciar a inicialização automática com o sistema operacional."""

from typing import Protocol
from infrastructure.logging_and_config.settings import OptimizationResult


class StartupPort(Protocol):
    """Contrato para verificar, ativar e desativar o início automático do Zerphyx."""

    def is_enabled(self) -> bool:
        """Verifica se a inicialização automática com o Windows está habilitada."""
        ...

    def enable(self) -> OptimizationResult:
        """Habilita a inicialização automática do Zerphyx minimizado na bandeja."""
        ...

    def disable(self) -> OptimizationResult:
        """Desabilita a inicialização automática do Zerphyx."""
        ...
