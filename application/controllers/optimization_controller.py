"""Controller de aplicacao para fluxo de otimizacao."""

from typing import List, Optional

from application.use_cases import (
    ActivateCompetitiveModeUseCase,
    AnalyzeEnvironmentUseCase,
    RestoreSystemUseCase,
)
from domain.services import ZerphyxOptimizer
from infrastructure.adapters.windows import (
    AdminAdapter,
    PowerAdapter,
    ProcessAdapter,
    RegistryAdapter,
    ServiceAdapter,
    TimerAdapter,
)
from infrastructure.logging_and_config.settings import OptimizationResult


class OptimizationController:
    """Monta dependencias e expoe casos de uso para a UI."""

    def __init__(self) -> None:
        optimizer = ZerphyxOptimizer(
            admin_service=AdminAdapter(),
            power_manager=PowerAdapter(),
            process_service=ProcessAdapter(),
            registry_service=RegistryAdapter(),
            windows_service=ServiceAdapter(),
            timer_service=TimerAdapter(),
        )
        self._optimizer = optimizer
        self._activate_use_case = ActivateCompetitiveModeUseCase(optimizer)
        self._restore_use_case = RestoreSystemUseCase(optimizer)
        self._analyze_use_case = AnalyzeEnvironmentUseCase(optimizer)

    @property
    def is_competitive_mode(self) -> bool:
        return self._optimizer.is_competitive_mode

    def validate_environment(self) -> OptimizationResult:
        return self._analyze_use_case.validate()

    def activate_competitive_mode(self) -> List[OptimizationResult]:
        return self._activate_use_case.execute()

    def deactivate_competitive_mode(self) -> List[OptimizationResult]:
        return self._restore_use_case.execute()

    def detect_game(self) -> OptimizationResult:
        return self._analyze_use_case.detect_game()

    def optimize_game_process(self, name: str, pid: int) -> OptimizationResult:
        return self._optimizer.optimize_game_process(name, pid)

    def handle_game_stopped(self, name: str, pid: int) -> OptimizationResult:
        return self._optimizer.handle_game_stopped(name, pid)

    def check_and_optimize_running_game(self) -> Optional[OptimizationResult]:
        return self._optimizer.check_and_optimize_running_game()
