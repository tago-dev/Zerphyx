"""Adapter Windows para gerenciamento de servicos."""

import subprocess
from typing import Any

from infrastructure.logging_and_config import get_logger
from infrastructure.logging_and_config.settings import (
    COMPETITIVE_TUNABLE_SERVICES,
    CRITICAL_SERVICES,
    OptimizationResult,
)

_START_TYPE_TO_SC = {
    "AUTO_START": "auto",
    "DEMAND_START": "demand",
    "DISABLED": "disabled",
}


class ServiceAdapter:
    """Aplica perfil competitivo para servicos nao-criticos com rollback."""

    def __init__(self) -> None:
        self._logger = get_logger()
        self._original_states: dict[str, dict[str, Any]] = {}

    def _run_sc(self, args: list[str]) -> subprocess.CompletedProcess[str]:
        return subprocess.run(
            ["sc", *args],
            capture_output=True,
            text=True,
            timeout=10,
        )

    def _query_running(self, name: str) -> bool | None:
        result = self._run_sc(["query", name])
        if result.returncode != 0:
            if "does not exist" in result.stderr.lower():
                return None
            raise RuntimeError(result.stderr.strip() or result.stdout.strip())

        for line in result.stdout.splitlines():
            if "STATE" in line and ":" in line:
                return "RUNNING" in line
        return False

    def _query_start_type(self, name: str) -> str | None:
        result = self._run_sc(["qc", name])
        if result.returncode != 0:
            if "does not exist" in result.stderr.lower():
                return None
            raise RuntimeError(result.stderr.strip() or result.stdout.strip())

        for line in result.stdout.splitlines():
            if "START_TYPE" in line:
                upper = line.upper()
                if "AUTO_START" in upper:
                    return "AUTO_START"
                if "DEMAND_START" in upper:
                    return "DEMAND_START"
                if "DISABLED" in upper:
                    return "DISABLED"
        return "DEMAND_START"

    def _set_start_type(self, name: str, start_type: str) -> None:
        sc_value = _START_TYPE_TO_SC[start_type]
        result = self._run_sc(["config", name, "start=", sc_value])
        if result.returncode != 0:
            raise RuntimeError(result.stderr.strip() or result.stdout.strip())

    def _stop_service(self, name: str) -> None:
        result = self._run_sc(["stop", name])
        if result.returncode != 0 and "not started" not in result.stdout.lower():
            raise RuntimeError(result.stderr.strip() or result.stdout.strip())

    def _start_service(self, name: str) -> None:
        result = self._run_sc(["start", name])
        if result.returncode != 0 and "already running" not in result.stdout.lower():
            raise RuntimeError(result.stderr.strip() or result.stdout.strip())

    def apply_competitive_profile(
        self, services_to_disable: list[str] | None = None
    ) -> list[OptimizationResult]:
        results: list[OptimizationResult] = []
        target_services = (
            services_to_disable
            if services_to_disable is not None
            else COMPETITIVE_TUNABLE_SERVICES
        )
        for service_name in target_services:
            if service_name in CRITICAL_SERVICES:
                results.append(
                    OptimizationResult(
                        success=False,
                        action="service_profile_apply",
                        message=f"Blocked critical service: {service_name}",
                    )
                )
                continue

            try:
                running = self._query_running(service_name)
                start_type = self._query_start_type(service_name)
                if running is None or start_type is None:
                    results.append(
                        OptimizationResult(
                            success=True,
                            action="service_profile_apply",
                            message=f"Service not present: {service_name}",
                            new_value="noop",
                        )
                    )
                    continue

                self._original_states[service_name] = {
                    "running": running,
                    "start_type": start_type,
                }

                if running:
                    self._stop_service(service_name)
                self._set_start_type(service_name, "DISABLED")

                self._logger.log_modification(
                    f"Service ({service_name})",
                    f"{start_type}/running={running}",
                    "DISABLED/running=False",
                )
                results.append(
                    OptimizationResult(
                        success=True,
                        action="service_profile_apply",
                        message=f"Applied competitive profile to {service_name}",
                        original_value={"running": running, "start_type": start_type},
                        new_value={"running": False, "start_type": "DISABLED"},
                    )
                )
            except Exception as exc:
                self._logger.error(f"Failed service profile for {service_name}: {exc}")
                results.append(
                    OptimizationResult(
                        success=False,
                        action="service_profile_apply",
                        message=f"Failed to apply profile to {service_name}: {exc}",
                    )
                )
        return results

    def restore_defaults(self) -> list[OptimizationResult]:
        if not self._original_states:
            return [
                OptimizationResult(
                    success=True,
                    action="service_restore",
                    message="No service changes to restore.",
                    new_value="noop",
                )
            ]

        results: list[OptimizationResult] = []
        for service_name, original in list(self._original_states.items()):
            try:
                start_type = str(original["start_type"])
                running = bool(original["running"])

                self._set_start_type(service_name, start_type)
                if running:
                    self._start_service(service_name)

                self._logger.log_restoration(
                    f"Service ({service_name})",
                    f"{start_type}/running={running}",
                )
                results.append(
                    OptimizationResult(
                        success=True,
                        action="service_restore",
                        message=f"Restored {service_name} to original state",
                    )
                )
                del self._original_states[service_name]
            except Exception as exc:
                self._logger.error(f"Failed service restore for {service_name}: {exc}")
                results.append(
                    OptimizationResult(
                        success=False,
                        action="service_restore",
                        message=f"Failed to restore {service_name}: {exc}",
                    )
                )
        return results

    def snapshot_state(self) -> dict[str, object]:
        services: dict[str, dict[str, Any]] = {}
        for service_name in COMPETITIVE_TUNABLE_SERVICES:
            try:
                running = self._query_running(service_name)
                start_type = self._query_start_type(service_name)
                if running is None or start_type is None:
                    continue
                services[service_name] = {
                    "running": running,
                    "start_type": start_type,
                }
            except Exception:
                continue
        return {"services": services}

    def restore_from_snapshot(self, snapshot: dict[str, object]) -> list[OptimizationResult]:
        states = snapshot.get("services", snapshot.get("original_states", {}))
        if isinstance(states, dict):
            self._original_states = states
        return self.restore_defaults()
