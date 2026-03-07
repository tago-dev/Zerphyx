"""Testes para TimerAdapter."""

import pytest
from unittest.mock import patch, MagicMock


@pytest.fixture
def adapter():
    with patch("infrastructure.adapters.windows.timer_adapter.get_logger"):
        with patch("infrastructure.adapters.windows.timer_adapter._winmm") as mock_winmm:
            mock_winmm.timeBeginPeriod.return_value = 0
            mock_winmm.timeEndPeriod.return_value = 0
            from infrastructure.adapters.windows.timer_adapter import TimerAdapter
            yield TimerAdapter(), mock_winmm


class TestSetHighResolution:
    def test_sets_resolution_success(self, adapter):
        timer, mock_winmm = adapter
        result = timer.set_high_resolution()
        mock_winmm.timeBeginPeriod.assert_called_once_with(1)
        assert result.success is True
        assert result.action == "timer_resolution"
        assert timer._active is True

    def test_already_active_does_not_call_again(self, adapter):
        timer, mock_winmm = adapter
        timer.set_high_resolution()
        mock_winmm.reset_mock()
        result = timer.set_high_resolution()
        mock_winmm.timeBeginPeriod.assert_not_called()
        assert result.success is True

    def test_non_zero_return_still_success(self, adapter):
        timer, mock_winmm = adapter
        mock_winmm.timeBeginPeriod.return_value = 97  # TIMERR_NOCANDO
        result = timer.set_high_resolution()
        assert result.success is True
        assert timer._active is True


class TestRestoreResolution:
    def test_restore_when_not_active_is_noop(self, adapter):
        timer, mock_winmm = adapter
        result = timer.restore_resolution()
        mock_winmm.timeEndPeriod.assert_not_called()
        assert result.success is True
        assert result.new_value == "noop"

    def test_restore_calls_end_period(self, adapter):
        timer, mock_winmm = adapter
        timer.set_high_resolution()
        mock_winmm.reset_mock()

        result = timer.restore_resolution()

        mock_winmm.timeEndPeriod.assert_called_once_with(1)
        assert result.success is True
        assert timer._active is False

    def test_restore_after_restore_is_noop(self, adapter):
        timer, mock_winmm = adapter
        timer.set_high_resolution()
        timer.restore_resolution()
        mock_winmm.reset_mock()

        result = timer.restore_resolution()
        mock_winmm.timeEndPeriod.assert_not_called()
        assert result.new_value == "noop"
