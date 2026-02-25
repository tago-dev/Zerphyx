"""Use case para ativacao do modo competitivo."""

from typing import List

from domain.services import ZerphyxOptimizer
from infrastructure.logging_and_config.settings import OptimizationResult


class ActivateCompetitiveModeUseCase:
    """Dispara a sequencia de ativacao."""

    def __init__(self, optimizer: ZerphyxOptimizer) -> None:
        self._optimizer = optimizer

    def execute(self) -> List[OptimizationResult]:
        return self._optimizer.activate_competitive_mode()
