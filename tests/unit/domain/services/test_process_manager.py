"""Testes para ProcessManager."""

import pytest
from unittest.mock import MagicMock, patch

from domain.services.process_manager import ProcessManager
from infrastructure.logging_and_config.settings import OptimizationResult


def _ok(action="test", message="ok", **kw):
    return OptimizationResult(success=True, action=action, message=message, **kw)


def _fail(action="test", message="fail"):
    return OptimizationResult(success=False, action=action, message=message)


@pytest.fixture
def proc_service():
    svc = MagicMock()
    svc.original_priorities = {}
    svc.find_game_process.return_value = None
    svc.get_game_name.return_value = "Test Game"
    svc.set_high_priority.return_value = _ok("process_priority", "Set HIGH", new_value=128)
    svc.restore_all_priorities.return_value = [_ok("priority_restore", "Restored")]
    return svc


@pytest.fixture
def manager(proc_service):
    # logger cai em NullLogger: o dominio nao precisa mais de patch
    return ProcessManager(proc_service)


class TestDetectAndOptimize:
    def test_no_game_returns_game_detection_with_no_new_value(self, manager, proc_service):
        proc_service.find_game_process.return_value = None
        result = manager.detect_and_optimize()
        assert result.action == "game_detection"
        assert result.success is True
        assert result.new_value is None
        assert manager.optimized_pid is None

    def test_game_found_sets_high_priority(self, manager, proc_service):
        fake_proc = MagicMock()
        fake_proc.pid = 1234
        fake_proc.name.return_value = "cs2.exe"
        proc_service.find_game_process.return_value = fake_proc
        proc_service.get_game_name.return_value = "Counter-Strike 2"

        result = manager.detect_and_optimize()

        proc_service.set_high_priority.assert_called_once_with(1234)
        assert result.action == "process_priority"
        assert manager.optimized_pid == 1234
        assert manager.optimized_game == "Counter-Strike 2"

    def test_game_found_but_priority_fails_clears_pid(self, manager, proc_service):
        fake_proc = MagicMock()
        fake_proc.pid = 99
        fake_proc.name.return_value = "game.exe"
        proc_service.find_game_process.return_value = fake_proc
        proc_service.set_high_priority.return_value = _fail("process_priority")

        manager.detect_and_optimize()

        assert manager.optimized_pid is None


class TestRestore:
    def test_restore_no_priorities_returns_noop(self, manager, proc_service):
        proc_service.original_priorities = {}
        result = manager.restore()
        assert result.success is True
        assert result.action == "priority_restore"
        proc_service.restore_all_priorities.assert_not_called()

    def test_restore_all_success(self, manager, proc_service):
        proc_service.original_priorities = {1234: 8}
        result = manager.restore()
        assert result.success is True
        assert result.action == "priority_restore"
        assert manager.optimized_pid is None

    def test_restore_partial_failure(self, manager, proc_service):
        proc_service.original_priorities = {1: 8, 2: 8}
        proc_service.restore_all_priorities.return_value = [
            _ok("priority_restore", "ok"),
            _fail("priority_restore", "denied"),
        ]
        result = manager.restore()
        assert result.success is False
        assert "1/2" in result.message
