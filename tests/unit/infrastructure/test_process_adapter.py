"""Testes para ProcessAdapter."""

import pytest
import psutil
from unittest.mock import patch, MagicMock

from infrastructure.adapters.windows.process_adapter import ProcessAdapter


@pytest.fixture
def adapter():
    with patch("infrastructure.adapters.windows.process_adapter.get_logger"):
        return ProcessAdapter()


def _fake_proc(name="cs2.exe", pid=1234):
    proc = MagicMock(spec=psutil.Process)
    proc.info = {"pid": pid, "name": name}
    proc.pid = pid
    proc.name.return_value = name
    proc.nice.return_value = psutil.NORMAL_PRIORITY_CLASS
    return proc


class TestFindGameProcess:
    def test_finds_known_game(self, adapter):
        fake = _fake_proc("cs2.exe", 100)
        with patch("psutil.process_iter", return_value=[fake]):
            result = adapter.find_game_process()
        assert result is fake

    def test_returns_none_when_no_game(self, adapter):
        other = _fake_proc("notepad.exe", 200)
        with patch("psutil.process_iter", return_value=[other]):
            result = adapter.find_game_process()
        assert result is None

    def test_skips_no_such_process(self, adapter):
        dying = _fake_proc("cs2.exe", 99)
        dying.info = MagicMock(side_effect=psutil.NoSuchProcess(99))
        with patch("psutil.process_iter", return_value=[dying]):
            result = adapter.find_game_process()
        assert result is None


class TestSetHighPriority:
    def test_sets_priority_successfully(self, adapter):
        proc = MagicMock(spec=psutil.Process)
        proc.nice.return_value = psutil.NORMAL_PRIORITY_CLASS
        proc.name.return_value = "cs2.exe"
        with patch("psutil.Process", return_value=proc):
            result = adapter.set_high_priority(1234)
        assert result.success is True
        assert result.action == "process_priority"
        proc.nice.assert_called_with(psutil.HIGH_PRIORITY_CLASS)

    def test_already_high_priority(self, adapter):
        proc = MagicMock(spec=psutil.Process)
        proc.nice.return_value = psutil.HIGH_PRIORITY_CLASS
        proc.name.return_value = "cs2.exe"
        with patch("psutil.Process", return_value=proc):
            result = adapter.set_high_priority(1234)
        assert result.success is True
        assert result.original_value == psutil.HIGH_PRIORITY_CLASS

    def test_access_denied_returns_failure(self, adapter):
        proc = MagicMock(spec=psutil.Process)
        proc.nice.side_effect = [psutil.NORMAL_PRIORITY_CLASS, psutil.AccessDenied(1234)]
        with patch("psutil.Process", return_value=proc):
            result = adapter.set_high_priority(1234)
        assert result.success is False
        assert "denied" in result.message.lower()

    def test_no_such_process_returns_failure(self, adapter):
        with patch("psutil.Process", side_effect=psutil.NoSuchProcess(1234)):
            result = adapter.set_high_priority(1234)
        assert result.success is False


class TestRestorePriority:
    def test_nothing_stored_returns_noop(self, adapter):
        result = adapter.restore_priority(9999)
        assert result.success is True
        assert "nothing" in result.message.lower()

    def test_restores_original(self, adapter):
        adapter._original_priorities[42] = psutil.NORMAL_PRIORITY_CLASS
        proc = MagicMock(spec=psutil.Process)
        proc.name.return_value = "game.exe"
        with patch("psutil.Process", return_value=proc):
            result = adapter.restore_priority(42)
        assert result.success is True
        proc.nice.assert_called_with(psutil.NORMAL_PRIORITY_CLASS)
        assert 42 not in adapter._original_priorities

    def test_process_gone_still_success(self, adapter):
        adapter._original_priorities[55] = psutil.NORMAL_PRIORITY_CLASS
        with patch("psutil.Process", side_effect=psutil.NoSuchProcess(55)):
            result = adapter.restore_priority(55)
        assert result.success is True
        assert 55 not in adapter._original_priorities


class TestRestoreAllPriorities:
    def test_restores_all(self, adapter):
        adapter._original_priorities = {1: 32, 2: 32}
        proc = MagicMock(spec=psutil.Process)
        proc.name.return_value = "game.exe"
        with patch("psutil.Process", return_value=proc):
            results = adapter.restore_all_priorities()
        assert len(results) == 2
        assert all(r.success for r in results)
