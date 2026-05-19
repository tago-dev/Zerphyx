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
        store.verify.return_value = True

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

    def test_process_priorities_are_restored(self, patched_recovery):
        manager, store, _power, process, *_ = patched_recovery
        store.load_latest_active.return_value = {
            "id": "pri-1",
            "snapshot": {
                "power_plan_before": None,
                "process_priorities_before": {"1234": 8, "5678": 4},
                "registry_snapshot": {},
                "service_snapshot": {},
            },
        }

        manager.recover_if_needed()

        process.restore_snapshot.assert_called_once()
        (parsed,), _ = process.restore_snapshot.call_args
        assert parsed == {1234: 8, 5678: 4}

    def test_registry_and_service_snapshots_are_forwarded(self, patched_recovery):
        manager, store, _power, _process, registry, service = patched_recovery
        reg_snap = {"values": {"k": "v"}}
        svc_snap = {"services": {"s": {}}}
        store.load_latest_active.return_value = {
            "id": "snap-1",
            "snapshot": {
                "power_plan_before": None,
                "process_priorities_before": {},
                "registry_snapshot": reg_snap,
                "service_snapshot": svc_snap,
            },
        }

        manager.recover_if_needed()

        registry.restore_from_snapshot.assert_called_once_with(reg_snap)
        service.restore_from_snapshot.assert_called_once_with(svc_snap)

    def test_recovery_skips_empty_snapshots(self, patched_recovery):
        manager, store, _power, _process, registry, service = patched_recovery
        store.load_latest_active.return_value = {
            "id": "empty",
            "snapshot": {
                "power_plan_before": None,
                "process_priorities_before": {},
                "registry_snapshot": "not-a-dict",
                "service_snapshot": None,
            },
        }

        manager.recover_if_needed()

        registry.restore_from_snapshot.assert_not_called()
        service.restore_from_snapshot.assert_not_called()

    def test_partial_registry_failure_marks_session_failed(self, patched_recovery):
        manager, store, _power, _process, registry, _service = patched_recovery
        registry.restore_from_snapshot.return_value = [
            _ok("registry_restore"),
            _fail("registry_restore"),
        ]
        store.load_latest_active.return_value = {
            "id": "partial",
            "snapshot": {
                "power_plan_before": "guid",
                "process_priorities_before": {},
                "registry_snapshot": {"values": {}},
                "service_snapshot": {},
            },
        }

        results = manager.recover_if_needed()

        store.update_status.assert_called_with("partial", "failed")
        assert results[-1].action == "recovery_finalize"
        assert results[-1].success is False
        assert "Manual verification" in results[-1].message

    def test_missing_snapshot_key_is_handled_gracefully(self, patched_recovery):
        manager, store, power, process, registry, service = patched_recovery
        store.load_latest_active.return_value = {"id": "bare"}

        results = manager.recover_if_needed()

        power.restore_to_plan.assert_not_called()
        process.restore_snapshot.assert_not_called()
        assert results[-1].action == "recovery_finalize"
        assert results[-1].success is True

    def test_integrity_failure_aborts_recovery(self, patched_recovery):
        manager, store, power, process, registry, service = patched_recovery
        store.load_latest_active.return_value = {"id": "corrupted-123"}
        store.verify.return_value = False

        results = manager.recover_if_needed()

        assert len(results) == 1
        assert results[0].success is False
        assert results[0].action == "recovery_check"
        assert results[0].new_value == "integrity_failure"
        assert "integrity check failed" in results[0].message

        # Ensure no system mutation adapters were called
        power.restore_to_plan.assert_not_called()
        process.restore_snapshot.assert_not_called()
        registry.restore_from_snapshot.assert_not_called()
        service.restore_from_snapshot.assert_not_called()

        # Ensure session was marked as failed
        store.update_status.assert_called_once_with("corrupted-123", "failed")
