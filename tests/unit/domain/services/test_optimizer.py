"""Testes para ZerphyxOptimizer."""

import pytest
from unittest.mock import MagicMock, patch

from domain.services.optimizer import ZerphyxOptimizer
from infrastructure.logging_and_config.settings import OptimizationResult


def _ok(action="test", message="ok", **kw):
    return OptimizationResult(success=True, action=action, message=message, **kw)


def _fail(action="test", message="fail"):
    return OptimizationResult(success=False, action=action, message=message)


@pytest.fixture
def optimizer(mock_admin, mock_power, mock_process, mock_registry, mock_service, mock_timer):
    with patch("domain.services.optimizer.SessionStore"):
        yield ZerphyxOptimizer(
            admin_service=mock_admin,
            power_manager=mock_power,
            process_service=mock_process,
            registry_service=mock_registry,
            windows_service=mock_service,
            timer_service=mock_timer,
        )


@pytest.fixture
def optimizer_with_game(optimizer, mock_process):
    fake_proc = MagicMock()
    fake_proc.pid = 1234
    fake_proc.name.return_value = "cs2.exe"
    mock_process.find_game_process.return_value = fake_proc
    mock_process.get_game_name.return_value = "Counter-Strike 2"
    mock_process.set_high_priority.return_value = _ok(
        "process_priority", "Set HIGH", original_value=8, new_value=128
    )
    return optimizer


class TestValidateEnvironment:
    def test_admin_ok(self, optimizer, mock_admin):
        result = optimizer.validate_environment()
        assert result.success is True
        assert result.action == "environment_check"

    def test_admin_fail_propagates(self, optimizer, mock_admin):
        mock_admin.check_admin.return_value = _fail("admin_check", "Not admin")
        result = optimizer.validate_environment()
        assert result.success is False
        assert result.action == "admin_check"


class TestTransactionFailed:
    def test_all_success_no_failure(self, optimizer):
        results = [_ok("registry_tweak_apply"), _ok("power_plan_switch")]
        assert optimizer._transaction_failed(results) is False

    def test_any_failure_returns_true(self, optimizer):
        results = [_ok("registry_tweak_apply"), _fail("service_profile_apply")]
        assert optimizer._transaction_failed(results) is True

    def test_game_detection_no_value_does_not_fail(self, optimizer):
        results = [_ok("game_detection", new_value=None)]
        assert optimizer._transaction_failed(results) is False

    def test_game_detection_with_value_does_not_fail(self, optimizer):
        results = [_ok("game_detection", new_value="Counter-Strike 2")]
        assert optimizer._transaction_failed(results) is False


class TestActivateCompetitiveMode:
    def test_activate_success(self, optimizer_with_game, mock_power, mock_process):
        mock_power.original_plan_guid = "hp-guid"
        results = optimizer_with_game.activate_competitive_mode()
        assert any(r.action == "competitive_mode_restore_summary" for r in results) is False
        assert optimizer_with_game.is_competitive_mode is True

    def test_activate_already_active(self, optimizer_with_game):
        optimizer_with_game._state.is_competitive_mode = True
        results = optimizer_with_game.activate_competitive_mode()
        assert len(results) == 1
        assert results[0].success is False
        assert "already active" in results[0].message

    def test_activate_aborts_if_admin_fails(self, optimizer, mock_admin):
        mock_admin.check_admin.return_value = _fail("admin_check", "Not admin")
        results = optimizer.activate_competitive_mode()
        assert optimizer.is_competitive_mode is False
        assert any(not r.success for r in results)

    def test_activate_rollback_when_registry_fails(
        self, optimizer_with_game, mock_registry
    ):
        mock_registry.apply_competitive_tweaks.return_value = [
            _fail("registry_tweak_apply", "winreg denied")
        ]
        results = optimizer_with_game.activate_competitive_mode()
        assert optimizer_with_game.is_competitive_mode is False
        mock_registry.restore_defaults.assert_called()

    def test_activate_succeeds_when_no_game_detected(
        self, optimizer, mock_process
    ):
        mock_process.find_game_process.return_value = None
        results = optimizer.activate_competitive_mode()
        assert optimizer.is_competitive_mode is True
        assert not any(
            r.action == "competitive_mode" and not r.success for r in results
        )

    def test_activate_calls_timer_set(self, optimizer_with_game, mock_timer):
        mock_power = optimizer_with_game._power_manager
        mock_power.original_plan_guid = "hp"
        optimizer_with_game.activate_competitive_mode()
        mock_timer.set_high_resolution.assert_called_once()

    def test_rollback_restores_timer(self, optimizer_with_game, mock_timer, mock_registry):
        mock_registry.apply_competitive_tweaks.return_value = [
            _fail("registry_tweak_apply", "denied")
        ]
        optimizer_with_game.activate_competitive_mode()
        mock_timer.restore_resolution.assert_called()


class TestDeactivateCompetitiveMode:
    def test_deactivate_when_not_active_returns_noop(self, optimizer, mock_process):
        mock_process.original_priorities = {}
        optimizer._power_manager.original_plan_guid = None
        results = optimizer.deactivate_competitive_mode()
        assert any(r.new_value == "noop" for r in results)

    def test_deactivate_success(self, optimizer_with_game, mock_power, mock_process):
        optimizer_with_game._state.is_competitive_mode = True
        mock_power.original_plan_guid = "balanced"
        mock_process.original_priorities = {1234: 8}

        results = optimizer_with_game.deactivate_competitive_mode()

        summary = next(
            r for r in results if r.action == "competitive_mode_restore_summary"
        )
        assert summary.success is True
        assert optimizer_with_game.is_competitive_mode is False

    def test_deactivate_calls_timer_restore(self, optimizer_with_game, mock_timer):
        optimizer_with_game._state.is_competitive_mode = True
        optimizer_with_game.deactivate_competitive_mode()
        mock_timer.restore_resolution.assert_called()

    def test_deactivate_partial_failure_in_summary(
        self, optimizer_with_game, mock_registry
    ):
        optimizer_with_game._state.is_competitive_mode = True
        mock_registry.restore_defaults.return_value = [
            _fail("registry_restore", "denied")
        ]
        results = optimizer_with_game.deactivate_competitive_mode()
        summary = next(
            r for r in results if r.action == "competitive_mode_restore_summary"
        )
        assert summary.success is False


class TestDetectGame:
    def test_no_game(self, optimizer, mock_process):
        mock_process.find_game_process.return_value = None
        result = optimizer.detect_game()
        assert result.success is True
        assert result.new_value is None

    def test_game_detected(self, optimizer, mock_process):
        fake = MagicMock()
        fake.pid = 42
        fake.name.return_value = "cs2.exe"
        mock_process.find_game_process.return_value = fake
        mock_process.get_game_name.return_value = "Counter-Strike 2"

        result = optimizer.detect_game()
        assert result.new_value == "Counter-Strike 2"
        assert "42" in result.message


class TestRollbackAfterFailure:
    def test_rollback_marks_session_failed_and_resets_state(
        self, optimizer_with_game, mock_registry, mock_power
    ):
        mock_power.original_plan_guid = "hp"
        mock_registry.apply_competitive_tweaks.return_value = [
            _fail("registry_tweak_apply", "denied")
        ]
        results = optimizer_with_game.activate_competitive_mode()
        final = results[-1]
        assert final.success is False
        assert final.new_value == "failed"
        assert optimizer_with_game.is_competitive_mode is False
        assert optimizer_with_game._state.original_power_plan is None

    def test_rollback_when_power_failed_restores_process(
        self, optimizer_with_game, mock_power, mock_process
    ):
        mock_power.original_plan_guid = "hp"
        mock_power.set_high_performance.return_value = _fail(
            "power_plan_switch", "denied"
        )
        mock_process.original_priorities = {1234: 8}
        optimizer_with_game.activate_competitive_mode()
        mock_power.restore_original.assert_called()

    def test_rollback_skips_power_restore_when_no_original_plan(
        self, optimizer_with_game, mock_registry, mock_power
    ):
        mock_power.original_plan_guid = None
        mock_registry.apply_competitive_tweaks.return_value = [
            _fail("registry_tweak_apply", "denied")
        ]
        optimizer_with_game.activate_competitive_mode()
        mock_power.restore_original.assert_not_called()

    def test_rollback_always_restores_registry_service_and_timer(
        self, optimizer_with_game, mock_registry, mock_service, mock_timer
    ):
        mock_registry.apply_competitive_tweaks.return_value = [
            _fail("registry_tweak_apply", "denied")
        ]
        optimizer_with_game.activate_competitive_mode()
        mock_registry.restore_defaults.assert_called()
        mock_service.restore_defaults.assert_called()
        mock_timer.restore_resolution.assert_called()


class TestRestorableState:
    def test_has_restorable_state_with_power_plan(self, optimizer, mock_power):
        mock_power.original_plan_guid = "hp"
        assert optimizer._has_restorable_state() is True

    def test_has_restorable_state_with_priorities(self, optimizer, mock_process, mock_power):
        mock_power.original_plan_guid = None
        mock_process.original_priorities = {1: 8}
        assert optimizer._has_restorable_state() is True

    def test_no_restorable_state(self, optimizer, mock_process, mock_power):
        mock_power.original_plan_guid = None
        mock_process.original_priorities = {}
        assert optimizer._has_restorable_state() is False
