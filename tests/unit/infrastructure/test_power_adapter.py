"""Testes para PowerAdapter."""

import subprocess
import pytest
from unittest.mock import patch, MagicMock

from infrastructure.adapters.windows.power_adapter import PowerAdapter
from infrastructure.logging_and_config.settings import POWER_PLAN_HIGH_PERFORMANCE


_HP_GUID = POWER_PLAN_HIGH_PERFORMANCE
_BALANCED_GUID = "381b4222-f694-41f0-9685-ff5bb260df2e"


def _proc(stdout="", returncode=0):
    p = MagicMock(spec=subprocess.CompletedProcess)
    p.stdout = stdout
    p.stderr = ""
    p.returncode = returncode
    return p


@pytest.fixture
def adapter():
    with patch("infrastructure.adapters.windows.power_adapter.get_logger"):
        return PowerAdapter()


class TestGetActivePlan:
    def test_parses_guid_from_output(self, adapter):
        output = f"Power Scheme GUID: {_BALANCED_GUID}  (Balanced)"
        with patch("subprocess.run", return_value=_proc(stdout=output)):
            result = adapter.get_active_plan()
        assert result == _BALANCED_GUID

    def test_returns_none_when_no_guid(self, adapter):
        with patch("subprocess.run", return_value=_proc(stdout="no guid here")):
            result = adapter.get_active_plan()
        assert result is None

    def test_returns_none_on_timeout(self, adapter):
        with patch("subprocess.run", side_effect=subprocess.TimeoutExpired("powercfg", 10)):
            result = adapter.get_active_plan()
        assert result is None


class TestSetHighPerformance:
    def test_already_on_hp_plan(self, adapter):
        with patch.object(adapter, "get_active_plan", return_value=_HP_GUID):
            result = adapter.set_high_performance()
        assert result.success is True
        assert adapter.original_plan_guid is None

    def test_switches_to_hp(self, adapter):
        with (
            patch.object(adapter, "get_active_plan", return_value=_BALANCED_GUID),
            patch("subprocess.run", return_value=_proc()),
        ):
            result = adapter.set_high_performance()
        assert result.success is True
        assert adapter.original_plan_guid == _BALANCED_GUID

    def test_fails_when_subprocess_fails(self, adapter):
        with (
            patch.object(adapter, "get_active_plan", return_value=_BALANCED_GUID),
            patch("subprocess.run", return_value=_proc(returncode=1)),
        ):
            result = adapter.set_high_performance()
        assert result.success is False

    def test_returns_none_when_get_active_plan_fails(self, adapter):
        with patch.object(adapter, "get_active_plan", return_value=None):
            result = adapter.set_high_performance()
        assert result.success is False


class TestRestoreOriginal:
    def test_nothing_to_restore(self, adapter):
        result = adapter.restore_original()
        assert result.success is True
        assert result.new_value == "noop" or "nothing" in result.message.lower()

    def test_restores_successfully(self, adapter):
        adapter._original_plan_guid = _BALANCED_GUID
        with patch("subprocess.run", return_value=_proc()):
            result = adapter.restore_original()
        assert result.success is True
        assert adapter.original_plan_guid is None

    def test_restore_fails_when_subprocess_fails(self, adapter):
        adapter._original_plan_guid = _BALANCED_GUID
        with patch("subprocess.run", return_value=_proc(returncode=1)):
            result = adapter.restore_original()
        assert result.success is False
