"""Use case de analise de ambiente de execucao."""

from domain.services import ZerphyxOptimizer
from infrastructure.logging_and_config.settings import OptimizationResult


class AnalyzeEnvironmentUseCase:
    """Valida ambiente e detecta jogo suportado."""

    def __init__(self, optimizer: ZerphyxOptimizer) -> None:
        self._optimizer = optimizer

    def validate(self) -> OptimizationResult:
        return self._optimizer.validate_environment()

    def detect_game(self) -> OptimizationResult:
        return self._optimizer.detect_game()
