"""Teste de integração do fluxo completo do ZerphyxOptimizer.

Usa componentes de domínio reais (ZerphyxOptimizer, ProcessManager,
OptimizationPolicyEngine) com apenas os ports externos mockados.
"""

import pytest
from unittest.mock import MagicMock, patch

from domain.ports.session_store_port import InMemorySessionStore
from domain.services.optimizer import ZerphyxOptimizer
from domain.entities.game_profile import GameProfile
from infrastructure.logging_and_config.settings import OptimizationResult


def _ok(action, message="ok", **kw):
    return OptimizationResult(success=True, action=action, message=message, **kw)


def _fail(action, message="fail"):
    return OptimizationResult(success=False, action=action, message=message)


@pytest.fixture
def ports(mock_admin, mock_power, mock_process, mock_registry, mock_service, mock_timer):
    return {
        "admin": mock_admin,
        "power": mock_power,
        "process": mock_process,
        "registry": mock_registry,
        "service": mock_service,
        "timer": mock_timer,
    }


@pytest.fixture
def optimizer(ports, safety_validator):
    return ZerphyxOptimizer(
        admin_service=ports["admin"],
        power_manager=ports["power"],
        process_service=ports["process"],
        registry_service=ports["registry"],
        windows_service=ports["service"],
        timer_service=ports["timer"],
        safety_validator=safety_validator,
        session_store=InMemorySessionStore(),
    )


def _setup_game(ports, pid=1234, name="cs2.exe", game="Counter-Strike 2"):
    fake = MagicMock()
    fake.pid = pid
    fake.name.return_value = name
    ports["process"].find_game_process.return_value = fake
    ports["process"].get_game_name.return_value = game
    ports["process"].set_high_priority.return_value = _ok(
        "process_priority", "Set HIGH", original_value=8, new_value=128
    )
    ports["power"].original_plan_guid = "hp-guid"


class TestFullActivationFlow:
    def test_full_activation_with_game_succeeds(self, optimizer, ports):
        _setup_game(ports)

        profile = GameProfile(name="ultra", registry_tweaks=True, disable_services=["SysMain"])
        results = optimizer.activate_competitive_mode(profile)

        assert optimizer.is_competitive_mode is True
        assert any(r.action == "snapshot_create" and r.success for r in results)
        assert any(r.action == "service_profile_apply" for r in results)
        assert any(r.action == "registry_tweak_apply" for r in results)
        assert any(r.action == "power_plan_switch" for r in results)
        assert any(r.action == "process_priority" for r in results)
        assert any(r.action == "timer_resolution" for r in results)

    def test_activate_then_deactivate_restores_state(self, optimizer, ports):
        _setup_game(ports)
        ports["process"].original_priorities = {1234: 8}

        optimizer.activate_competitive_mode()
        assert optimizer.is_competitive_mode is True

        results = optimizer.deactivate_competitive_mode()

        summary = next(r for r in results if r.action == "competitive_mode_restore_summary")
        assert summary.success is True
        assert optimizer.is_competitive_mode is False

    def test_double_activation_blocked(self, optimizer, ports):
        _setup_game(ports)
        optimizer.activate_competitive_mode()

        results = optimizer.activate_competitive_mode()

        assert len(results) == 1
        assert results[0].success is False
        assert "already active" in results[0].message

    def test_activation_blocked_without_admin(self, optimizer, ports):
        _setup_game(ports)
        ports["admin"].check_admin.return_value = _fail("admin_check", "Not admin")

        results = optimizer.activate_competitive_mode()

        assert optimizer.is_competitive_mode is False
        assert not any(r.action == "snapshot_create" for r in results)

    def test_rollback_triggered_when_registry_fails(self, optimizer, ports):
        _setup_game(ports)
        ports["registry"].apply_competitive_tweaks.return_value = [
            _fail("registry_tweak_apply", "Access denied")
        ]

        profile = GameProfile(name="ultra", registry_tweaks=True)
        results = optimizer.activate_competitive_mode(profile)

        assert optimizer.is_competitive_mode is False
        ports["registry"].restore_defaults.assert_called()
        ports["service"].restore_defaults.assert_called()
        ports["timer"].restore_resolution.assert_called()
        assert any(
            r.action == "competitive_mode" and not r.success for r in results
        )

    def test_no_game_does_not_trigger_rollback(self, optimizer, ports):
        ports["process"].find_game_process.return_value = None

        results = optimizer.activate_competitive_mode()

        assert optimizer.is_competitive_mode is True
        ports["registry"].restore_defaults.assert_not_called()

    def test_deactivate_when_nothing_active_is_noop(self, optimizer, ports):
        ports["process"].original_priorities = {}
        ports["power"].original_plan_guid = None

        results = optimizer.deactivate_competitive_mode()

        assert any(r.new_value == "noop" for r in results)
        ports["registry"].restore_defaults.assert_not_called()

    def test_all_ports_called_in_order(self, optimizer, ports):
        _setup_game(ports)
        call_order = []

        ports["service"].apply_competitive_profile.side_effect = lambda *args: (
            call_order.append("service"),
            [_ok("service_profile_apply", new_value={"running": False})]
        )[-1]
        ports["registry"].apply_competitive_tweaks.side_effect = lambda: (
            call_order.append("registry"),
            [_ok("registry_tweak_apply")]
        )[-1]
        ports["power"].set_high_performance.side_effect = lambda: (
            call_order.append("power"),
            _ok("power_plan_switch")
        )[-1]
        ports["timer"].set_high_resolution.side_effect = lambda: (
            call_order.append("timer"),
            _ok("timer_resolution")
        )[-1]

        profile = GameProfile(name="ultra", registry_tweaks=True, disable_services=["SysMain"])
        optimizer.activate_competitive_mode(profile)

        assert call_order.index("service") < call_order.index("registry")
        assert call_order.index("registry") < call_order.index("power")
        assert call_order.index("power") < call_order.index("timer")
