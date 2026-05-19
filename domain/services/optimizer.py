"""Orquestrador transacional do modo competitivo."""

from typing import List, Optional
from uuid import uuid4

from domain.entities import OptimizationSession, OptimizationState
from domain.ports import (
    AdminPort,
    PowerPort,
    ProcessPort,
    RegistryPort,
    ServicePort,
    TimerPort,
)
from domain.services.optimization_policy_engine import OptimizationPolicyEngine
from domain.services.process_manager import ProcessManager
from domain.services.safety_validator import SafetyValidator
from infrastructure.logging_and_config import SessionStore, get_logger
from infrastructure.logging_and_config.settings import OptimizationResult


class ZerphyxOptimizer:
    """Coordena validacao, snapshot, aplicacao e rollback."""

    def __init__(
        self,
        admin_service: AdminPort,
        power_manager: PowerPort,
        process_service: ProcessPort,
        registry_service: RegistryPort,
        windows_service: ServicePort,
        timer_service: TimerPort,
        safety_validator: SafetyValidator | None = None,
    ) -> None:
        self._logger = get_logger()
        self._session_store = SessionStore()
        self._state = OptimizationState()
        self._admin_service = admin_service
        self._power_manager = power_manager
        self._process_service = process_service
        self._registry_service = registry_service
        self._windows_service = windows_service
        self._timer_service = timer_service
        self._process_manager = ProcessManager(self._process_service)
        self._policy = OptimizationPolicyEngine()
        self._safety_validator = safety_validator or SafetyValidator()
        self._current_session_id: str | None = None

    @property
    def state(self) -> OptimizationState:
        return self._state

    @property
    def is_competitive_mode(self) -> bool:
        return self._state.is_competitive_mode

    def _is_effective_optimization(self, result: OptimizationResult) -> bool:
        return self._policy.is_effective_optimization(result)

    def _has_restorable_state(self) -> bool:
        return bool(
            self._power_manager.original_plan_guid
            or self._process_service.original_priorities
        )

    def validate_environment(self) -> OptimizationResult:
        admin_result = self._admin_service.check_admin()
        if not admin_result.success:
            return admin_result

        self._logger.info("Environment validation passed")
        return OptimizationResult(
            success=True,
            action="environment_check",
            message="Environment ready for optimization",
        )

    def validate_safety(self) -> OptimizationResult:
        """Delegacao ao SafetyValidator antes de qualquer mutacao."""
        result = self._safety_validator.validate()
        if not result.success:
            self._logger.error(f"Safety validation failed: {result.message}")
        else:
            self._logger.info("Safety validation passed")
        return result

    def _create_session(self) -> OptimizationSession:
        session_id = str(uuid4())
        snapshot = {
            "power_plan_before": self._power_manager.get_active_plan(),
            "process_priorities_before": self._process_service.snapshot_priorities(),
            "registry_snapshot": self._registry_service.snapshot_state(),
            "service_snapshot": self._windows_service.snapshot_state(),
        }
        session = OptimizationSession(
            id=session_id,
            status="active",
            applied_actions=[],
            snapshot_reference=f"state/session_{session_id}.json",
            integrity_hash=None,
            snapshot=snapshot,
        )
        self._session_store.save(session.__dict__)
        session.integrity_hash = session.__dict__.get("integrity_hash")
        self._current_session_id = session_id
        return session

    def _mark_session(self, status: str) -> None:
        if self._current_session_id:
            self._session_store.update_status(self._current_session_id, status)

    def _update_session_snapshot(self) -> None:
        if not self._current_session_id:
            return
        snapshot = {
            "power_plan_before": self._state.original_power_plan,
            "process_priorities_before": self._process_service.original_priorities,
            "registry_snapshot": self._registry_service.snapshot_state(),
            "service_snapshot": self._windows_service.snapshot_state(),
        }
        self._session_store.update_snapshot(self._current_session_id, snapshot)

    def _transaction_failed(self, results: List[OptimizationResult]) -> bool:
        return any(not result.success for result in results)

    def _rollback_after_failure(self) -> List[OptimizationResult]:
        rollback_results: List[OptimizationResult] = []
        rollback_results.extend(self._registry_service.restore_defaults())
        rollback_results.extend(self._windows_service.restore_defaults())

        if self._power_manager.original_plan_guid:
            rollback_results.append(self._power_manager.restore_original())
        if self._process_service.original_priorities:
            rollback_results.append(self._process_manager.restore())
        rollback_results.append(self._timer_service.restore_resolution())
        return rollback_results

    def activate_competitive_mode(self) -> List[OptimizationResult]:
        results: List[OptimizationResult] = []

        if self._state.is_competitive_mode:
            results.append(
                OptimizationResult(
                    success=False,
                    action="competitive_mode",
                    message="Competitive mode is already active",
                )
            )
            return results

        self._logger.info("=" * 50)
        self._logger.info("ACTIVATING COMPETITIVE MODE")
        self._logger.info("=" * 50)

        safety_result = self.validate_safety()
        env_result = self.validate_environment()
        results.append(safety_result)
        results.append(env_result)
        if not env_result.success or not safety_result.success:
            self._logger.error("Pre-check failed - aborting")
            return results

        session = self._create_session()
        results.append(
            OptimizationResult(
                success=True,
                action="snapshot_create",
                message=f"Snapshot created: {session.snapshot_reference}",
                new_value=session.id,
            )
        )

        service_results = self._windows_service.apply_competitive_profile()
        results.extend(service_results)

        registry_results = self._registry_service.apply_competitive_tweaks()
        results.extend(registry_results)

        power_result = self._power_manager.set_high_performance()
        results.append(power_result)
        self._state.original_power_plan = self._power_manager.original_plan_guid

        process_result = self._process_manager.detect_and_optimize()
        results.append(process_result)
        self._state.optimized_process_pid = self._process_manager.optimized_pid

        timer_result = self._timer_service.set_high_resolution()
        results.append(timer_result)

        if self._transaction_failed(results):
            self._logger.error("Optimization failed. Triggering immediate rollback.")
            rollback_results = self._rollback_after_failure()
            results.extend(rollback_results)
            self._mark_session("failed")
            self._state = OptimizationState()
            results.append(
                OptimizationResult(
                    success=False,
                    action="competitive_mode",
                    message="Optimization aborted and rollback executed.",
                    new_value="failed",
                )
            )
            return results

        self._update_session_snapshot()
        self._state.is_competitive_mode = True
        self._state.modifications.extend(
            [result for result in results if self._is_effective_optimization(result)]
        )
        self._logger.info("Competitive Mode ACTIVE (transaction complete)")
        return results

    def deactivate_competitive_mode(self) -> List[OptimizationResult]:
        results: List[OptimizationResult] = []

        if not self._state.is_competitive_mode and not self._has_restorable_state():
            results.append(
                OptimizationResult(
                    success=True,
                    action="competitive_mode",
                    message="Competitive mode already inactive. Nothing to restore.",
                    new_value="noop",
                )
            )
            return results

        self._logger.info("=" * 50)
        self._logger.info("DEACTIVATING COMPETITIVE MODE")
        self._logger.info("=" * 50)

        results.extend(self._registry_service.restore_defaults())
        results.extend(self._windows_service.restore_defaults())

        if self._power_manager.original_plan_guid:
            results.append(self._power_manager.restore_original())
        else:
            results.append(
                OptimizationResult(
                    success=True,
                    action="power_plan_restore",
                    message="No power plan changes to restore",
                )
            )

        if self._process_service.original_priorities:
            results.append(self._process_manager.restore())
        else:
            results.append(
                OptimizationResult(
                    success=True,
                    action="priority_restore",
                    message="No process priorities to restore",
                )
            )

        results.append(self._timer_service.restore_resolution())

        failed_restores = [result for result in results if not result.success]
        if failed_restores:
            summary = OptimizationResult(
                success=False,
                action="competitive_mode_restore_summary",
                message="Restoration failed. Manual verification is required.",
                new_value="failed",
            )
            self._mark_session("failed")
        else:
            summary = OptimizationResult(
                success=True,
                action="competitive_mode_restore_summary",
                message="Restoration completed successfully.",
                new_value="complete",
            )
            self._mark_session("restored")
        results.append(summary)

        self._state = OptimizationState()
        self._current_session_id = None

        if summary.success:
            self._logger.info("Competitive Mode DEACTIVATED (restoration complete)")
        else:
            self._logger.error("Competitive Mode DEACTIVATED (restoration failed)")

        return results

    def detect_game(self) -> OptimizationResult:
        proc = self._process_service.find_game_process()
        if proc is None:
            return OptimizationResult(
                success=True,
                action="game_detection",
                message="No supported game detected",
            )

        game_name = self._process_service.get_game_name(proc.name())
        return OptimizationResult(
            success=True,
            action="game_detection",
            message=f"{game_name} detected (PID: {proc.pid})",
            new_value=game_name,
        )

    def optimize_game_process(self, name: str, pid: int) -> OptimizationResult:
        """Otimiza a prioridade de um processo de jogo recem-detectado."""
        if not self._state.is_competitive_mode:
            return OptimizationResult(
                success=True,
                action="process_priority",
                message="Competitive mode is not active. Priority optimization skipped.",
            )

        self._logger.info(f"Optimizing dynamically started game: {name} (PID: {pid})")
        result = self._process_service.set_high_priority(pid)
        if result.success:
            self._state.optimized_process_pid = pid
            self._update_session_snapshot()
            if self._is_effective_optimization(result):
                self._state.modifications.append(result)
        return result

    def handle_game_stopped(self, name: str, pid: int) -> OptimizationResult:
        """Trata o encerramento de um processo de jogo."""
        if self._state.optimized_process_pid == pid:
            self._state.optimized_process_pid = None

        if pid in self._process_service.original_priorities:
            self._process_service.restore_priority(pid)
            self._update_session_snapshot()

        return OptimizationResult(
            success=True,
            action="game_stopped",
            message=f"Game process {name} (PID: {pid}) stopped",
        )

    def check_and_optimize_running_game(self) -> Optional[OptimizationResult]:
        """Detecta jogo em execucao e o otimiza se o modo competitivo estiver ativo."""
        if not self._state.is_competitive_mode:
            return None

        # Se ja temos um processo otimizado, verifica se ele ainda esta ativo
        if self._state.optimized_process_pid:
            import psutil
            try:
                if not psutil.pid_exists(self._state.optimized_process_pid):
                    pid = self._state.optimized_process_pid
                    self.handle_game_stopped("", pid)
                else:
                    return None
            except Exception:
                pass

        result = self._process_manager.detect_and_optimize()
        if result.success and self._process_manager.optimized_pid:
            self._state.optimized_process_pid = self._process_manager.optimized_pid
            self._update_session_snapshot()
            if self._is_effective_optimization(result):
                self._state.modifications.append(result)
            return result
        return None
