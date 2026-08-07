"""Fixtures compartilhadas para todos os testes do Zerphyx."""

import pytest
from unittest.mock import MagicMock

from domain.services.safety_validator import SafetyValidator
from infrastructure.logging_and_config.settings import POLICY, OptimizationResult


# ---------------------------------------------------------------------------
# Helpers
# ---------------------------------------------------------------------------

def ok(action: str = "test", message: str = "ok", **kwargs) -> OptimizationResult:
    return OptimizationResult(success=True, action=action, message=message, **kwargs)


def fail(action: str = "test", message: str = "fail") -> OptimizationResult:
    return OptimizationResult(success=False, action=action, message=message)


# ---------------------------------------------------------------------------
# Mock ports
# ---------------------------------------------------------------------------

@pytest.fixture
def safety_validator():
    """Validador construido a partir da policy.toml realmente enviada.

    Antes o SafetyValidator lia a policy de um global de infraestrutura.
    Agora ela e injetada, entao os testes exercitam a tabela real em vez
    de um default implicito.
    """
    return SafetyValidator.from_policy(POLICY)


@pytest.fixture
def mock_admin():
    port = MagicMock()
    port.check_admin.return_value = ok("admin_check", "Admin OK")
    return port


@pytest.fixture
def mock_power():
    port = MagicMock()
    port.original_plan_guid = None
    port.get_active_plan.return_value = "balanced-guid-1234"
    port.set_high_performance.return_value = ok(
        "power_plan_switch", "Switched to HP",
        original_value="balanced-guid-1234",
        new_value="hp-guid-5678",
    )
    port.restore_original.return_value = ok("power_plan_restore", "Restored")
    return port


@pytest.fixture
def mock_process():
    port = MagicMock()
    port.original_priorities = {}
    port.find_game_process.return_value = None
    port.get_game_name.return_value = "Test Game"
    port.set_high_priority.return_value = ok(
        "process_priority", "Set HIGH",
        original_value=8,
        new_value=128,
    )
    port.restore_all_priorities.return_value = [ok("priority_restore", "Restored")]
    port.snapshot_priorities.return_value = {}
    port.is_process_alive.return_value = True
    return port


@pytest.fixture
def mock_registry():
    port = MagicMock()
    port.apply_competitive_tweaks.return_value = [
        ok("registry_tweak_apply", "Applied tweak")
    ]
    port.restore_defaults.return_value = [ok("registry_restore", "Restored")]
    port.snapshot_state.return_value = {"values": {}}
    return port


@pytest.fixture
def mock_service():
    port = MagicMock()
    port.apply_competitive_profile.return_value = [
        ok("service_profile_apply", "Applied profile", new_value={"running": False})
    ]
    port.restore_defaults.return_value = [ok("service_restore", "Restored")]
    port.snapshot_state.return_value = {"services": {}}
    return port


@pytest.fixture
def mock_timer():
    port = MagicMock()
    port.set_high_resolution.return_value = ok("timer_resolution", "Set 1ms")
    port.restore_resolution.return_value = ok("timer_resolution_restore", "Restored")
    return port
