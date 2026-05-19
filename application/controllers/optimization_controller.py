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
    StartupAdapter,
)
from infrastructure.logging_and_config import GameProfileStore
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
        
        # Novas dependências para a Fase 2
        self._startup_adapter = StartupAdapter()
        self._profile_store = GameProfileStore()

    @property
    def is_competitive_mode(self) -> bool:
        return self._optimizer.is_competitive_mode

    def validate_environment(self) -> OptimizationResult:
        return self._analyze_use_case.validate()

    def activate_competitive_mode(self) -> List[OptimizationResult]:
        # Busca o perfil padrão global
        profile_name = self._profile_store.get_default_profile()
        profile = self._profile_store.get_profile_by_name(profile_name)
        return self._activate_use_case.execute(profile)

    def deactivate_competitive_mode(self) -> List[OptimizationResult]:
        return self._restore_use_case.execute()

    def detect_game(self) -> OptimizationResult:
        return self._analyze_use_case.detect_game()

    def optimize_game_process(self, name: str, pid: int) -> OptimizationResult:
        # Busca o perfil de otimização mapeado para o jogo
        profile_name = self._profile_store.get_game_profile(name)
        profile = self._profile_store.get_profile_by_name(profile_name)
        return self._optimizer.optimize_game_process(name, pid, game_profile=profile)

    def handle_game_stopped(self, name: str, pid: int) -> OptimizationResult:
        return self._optimizer.handle_game_stopped(name, pid)

    def check_and_optimize_running_game(self) -> Optional[OptimizationResult]:
        return self._optimizer.check_and_optimize_running_game()

    # --- Métodos de Inicialização Automática ---
    
    def is_autostart_enabled(self) -> bool:
        return self._startup_adapter.is_enabled()

    def set_autostart_enabled(self, enabled: bool) -> OptimizationResult:
        if enabled:
            return self._startup_adapter.enable()
        else:
            return self._startup_adapter.disable()

    # --- Métodos de Controle do Store de Perfis ---

    def get_default_profile(self) -> str:
        return self._profile_store.get_default_profile()

    def set_default_profile(self, name: str) -> None:
        self._profile_store.set_default_profile(name)

    def get_game_profile(self, exe_name: str) -> str:
        return self._profile_store.get_game_profile(exe_name)

    def set_game_profile(self, exe_name: str, profile_name: str) -> None:
        self._profile_store.set_game_profile(exe_name, profile_name)

    def get_custom_profile_settings(self) -> dict:
        return self._profile_store.get_custom_profile_settings()

    def set_custom_profile_settings(self, settings: dict) -> None:
        self._profile_store.set_custom_profile_settings(settings)

