"""Testes para OptimizationPolicyEngine — lógica pura, sem mocks."""

import pytest
from domain.services.optimization_policy_engine import OptimizationPolicyEngine
from infrastructure.logging_and_config.settings import OptimizationResult


@pytest.fixture
def engine():
    return OptimizationPolicyEngine()


def _result(success, action, original=None, new=None):
    return OptimizationResult(
        success=success, action=action, message="test",
        original_value=original, new_value=new,
    )


class TestIsEffectiveOptimization:
    def test_failed_result_is_never_effective(self, engine):
        r = _result(False, "power_plan_switch", original="a", new="b")
        assert engine.is_effective_optimization(r) is False

    # power_plan_switch
    def test_power_plan_different_values_is_effective(self, engine):
        r = _result(True, "power_plan_switch", original="guid-a", new="guid-b")
        assert engine.is_effective_optimization(r) is True

    def test_power_plan_same_value_not_effective(self, engine):
        r = _result(True, "power_plan_switch", original="guid-a", new="guid-a")
        assert engine.is_effective_optimization(r) is False

    # process_priority
    def test_process_priority_changed_is_effective(self, engine):
        r = _result(True, "process_priority", original=8, new=128)
        assert engine.is_effective_optimization(r) is True

    def test_process_priority_unchanged_not_effective(self, engine):
        r = _result(True, "process_priority", original=128, new=128)
        assert engine.is_effective_optimization(r) is False

    # registry_tweak_apply
    def test_registry_tweak_applied_is_effective(self, engine):
        r = _result(True, "registry_tweak_apply", new=0)
        assert engine.is_effective_optimization(r) is True

    def test_registry_tweak_noop_not_effective(self, engine):
        r = _result(True, "registry_tweak_apply", new="noop")
        assert engine.is_effective_optimization(r) is False

    # service_profile_apply
    def test_service_profile_applied_is_effective(self, engine):
        r = _result(True, "service_profile_apply", new={"running": False})
        assert engine.is_effective_optimization(r) is True

    def test_service_profile_noop_not_effective(self, engine):
        r = _result(True, "service_profile_apply", new="noop")
        assert engine.is_effective_optimization(r) is False

    # unknown action
    def test_unknown_action_not_effective(self, engine):
        r = _result(True, "some_other_action", new="value")
        assert engine.is_effective_optimization(r) is False

    def test_snapshot_action_not_effective(self, engine):
        r = _result(True, "snapshot_create", new="session-id")
        assert engine.is_effective_optimization(r) is False
