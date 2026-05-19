"""Recovery manager para restauracao automatica apos crash."""

from infrastructure.adapters.windows import (
    PowerAdapter,
    ProcessAdapter,
    RegistryAdapter,
    ServiceAdapter,
)
from infrastructure.logging_and_config import SessionStore, get_logger
from infrastructure.logging_and_config.settings import OptimizationResult


class RecoveryManager:
    """Detecta sessao ativa e tenta restaurar estado do sistema."""

    def __init__(self) -> None:
        self._logger = get_logger()
        self._sessions = SessionStore()
        self._power = PowerAdapter()
        self._process = ProcessAdapter()
        self._registry = RegistryAdapter()
        self._service = ServiceAdapter()

    def recover_if_needed(self) -> list[OptimizationResult]:
        session = self._sessions.load_latest_active()
        if session is None:
            return [
                OptimizationResult(
                    success=True,
                    action="recovery_check",
                    message="No active session found",
                    new_value="noop",
                )
            ]

        session_id = session["id"]

        # Verificar integridade da sessao para evitar restauracao a partir de dados corrompidos ou alterados
        if not self._sessions.verify(session_id):
            self._logger.error(f"Active session integrity check FAILED for session {session_id}! Aborting recovery for system safety.")
            self._sessions.update_status(session_id, "failed")
            return [
                OptimizationResult(
                    success=False,
                    action="recovery_check",
                    message="Active session integrity check failed. System recovery aborted for safety.",
                    new_value="integrity_failure",
                )
            ]
        snapshot = session.get("snapshot", {})
        results: list[OptimizationResult] = []

        self._logger.warning(f"Active session detected ({session_id}). Starting recovery.")

        power_before = snapshot.get("power_plan_before")
        if power_before:
            results.append(self._power.restore_to_plan(power_before))

        priorities = snapshot.get("process_priorities_before", {})
        if priorities:
            parsed = {int(pid): int(value) for pid, value in priorities.items()}
            results.extend(self._process.restore_snapshot(parsed))

        registry_snapshot = snapshot.get("registry_snapshot", {})
        if isinstance(registry_snapshot, dict):
            results.extend(self._registry.restore_from_snapshot(registry_snapshot))

        service_snapshot = snapshot.get("service_snapshot", {})
        if isinstance(service_snapshot, dict):
            results.extend(self._service.restore_from_snapshot(service_snapshot))

        if any(not result.success for result in results):
            self._sessions.update_status(session_id, "failed")
            results.append(
                OptimizationResult(
                    success=False,
                    action="recovery_finalize",
                    message="Recovery failed. Manual verification is required.",
                    new_value="failed",
                )
            )
            return results

        self._sessions.update_status(session_id, "restored")
        results.append(
            OptimizationResult(
                success=True,
                action="recovery_finalize",
                message="Recovery completed successfully.",
                new_value="restored",
            )
        )
        return results
