"""Testes para RecoveryManager."""

import pytest
from unittest.mock import MagicMock, patch

from infrastructure.logging_and_config.settings import OptimizationResult


def _ok(action="test"):
    return OptimizationResult(success=True, action=action, message="ok")


def _fail(action="test"):
    return OptimizationResult(success=False, action=action, message="fail")


@pytest.fixture
def patched_recovery():
    """RecoveryManager com todos os adapters e SessionStore mockados."""
    with (
        patch("application.recovery_manager.PowerAdapter") as MockPower,
        patch("application.recovery_manager.ProcessAdapter") as MockProcess,
        patch("application.recovery_manager.RegistryAdapter") as MockRegistry,
        patch("application.recovery_manager.ServiceAdapter") as MockService,
        patch("application.recovery_manager.SessionStore") as MockStore,
    ):
        power = MagicMock()
        process = MagicMock()
        registry = MagicMock()
        service = MagicMock()
        store = MagicMock()

        power.restore_to_plan.return_value = _ok("power_plan_recovery_restore")
        process.restore_snapshot.return_value = [_ok("priority_restore")]
        registry.restore_from_snapshot.return_value = [_ok("registry_restore")]
        service.restore_from_snapshot.return_value = [_ok("service_restore")]

        MockPower.return_value = power
        MockProcess.return_value = process
        MockRegistry.return_value = registry
        MockService.return_value = service
        MockStore.return_value = store

        from application.recovery_manager import RecoveryManager
        manager = RecoveryManager()

        yield manager, store, power, process, registry, service


class TestRecoveryManager:
    def test_no_active_session_returns_noop(self, patched_recovery):
        manager, store, *_ = patched_recovery
        store.load_latest_active.return_value = None

        results = manager.recover_if_needed()

        assert len(results) == 1
        assert results[0].new_value == "noop"
        assert results[0].action == "recovery_check"

    def test_active_session_triggers_recovery(self, patched_recovery):
        manager, store, power, *_ = patched_recovery
        store.load_latest_active.return_value = {
            "id": "abc-123",
            "snapshot": {
                "power_plan_before": "balanced-guid",
                "process_priorities_before": {},
                "registry_snapshot": {},
                "service_snapshot": {},
            },
        }

        results = manager.recover_if_needed()

        power.restore_to_plan.assert_called_once_with("balanced-guid")
        summary = results[-1]
        assert summary.action == "recovery_finalize"
        assert summary.success is True
        store.update_status.assert_called_with("abc-123", "restored")

    def test_recovery_failure_marks_session_failed(self, patched_recovery):
        manager, store, power, *_ = patched_recovery
        store.load_latest_active.return_value = {
            "id": "abc-456",
            "snapshot": {"power_plan_before": "guid", "process_priorities_before": {}},
        }
        power.restore_to_plan.return_value = _fail("power_plan_recovery_restore")

        results = manager.recover_if_needed()

        summary = results[-1]
        assert summary.success is False
        store.update_status.assert_called_with("abc-456", "failed")

    def test_no_power_plan_skips_power_restore(self, patched_recovery):
        manager, store, power, *_ = patched_recovery
        store.load_latest_active.return_value = {
            "id": "abc-789",
            "snapshot": {
                "power_plan_before": None,
                "process_priorities_before": {},
            },
        }
        manager.recover_if_needed()
        power.restore_to_plan.assert_not_called()
