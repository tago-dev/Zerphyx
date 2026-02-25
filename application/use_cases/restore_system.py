"""Use case para restauracao do sistema."""

from typing import List

from domain.services import ZerphyxOptimizer
from infrastructure.logging_and_config.settings import OptimizationResult


class RestoreSystemUseCase:
    """Executa a restauracao das mudancas aplicadas."""

    def __init__(self, optimizer: ZerphyxOptimizer) -> None:
        self._optimizer = optimizer

    def execute(self) -> List[OptimizationResult]:
        return self._optimizer.deactivate_competitive_mode()
