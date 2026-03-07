"""Testes para os use cases de aplicação."""

import pytest
from unittest.mock import MagicMock, patch

from application.use_cases.activate_competitive_mode import ActivateCompetitiveModeUseCase
from application.use_cases.restore_system import RestoreSystemUseCase
from application.use_cases.analyze_environment import AnalyzeEnvironmentUseCase
from infrastructure.logging_and_config.settings import OptimizationResult


def _ok(action="test"):
    return OptimizationResult(success=True, action=action, message="ok")


@pytest.fixture
def mock_optimizer():
    opt = MagicMock()
    opt.activate_competitive_mode.return_value = [_ok("competitive_mode")]
    opt.deactivate_competitive_mode.return_value = [_ok("competitive_mode")]
    opt.validate_environment.return_value = _ok("environment_check")
    opt.detect_game.return_value = _ok("game_detection")
    return opt


class TestActivateCompetitiveModeUseCase:
    def test_delegates_to_optimizer(self, mock_optimizer):
        uc = ActivateCompetitiveModeUseCase(mock_optimizer)
        results = uc.execute()
        mock_optimizer.activate_competitive_mode.assert_called_once()
        assert results[0].action == "competitive_mode"

    def test_returns_optimizer_result(self, mock_optimizer):
        expected = [_ok("competitive_mode"), _ok("power_plan_switch")]
        mock_optimizer.activate_competitive_mode.return_value = expected
        uc = ActivateCompetitiveModeUseCase(mock_optimizer)
        assert uc.execute() == expected


class TestRestoreSystemUseCase:
    def test_delegates_to_optimizer(self, mock_optimizer):
        uc = RestoreSystemUseCase(mock_optimizer)
        results = uc.execute()
        mock_optimizer.deactivate_competitive_mode.assert_called_once()
        assert isinstance(results, list)

    def test_returns_optimizer_result(self, mock_optimizer):
        expected = [_ok("competitive_mode_restore_summary")]
        mock_optimizer.deactivate_competitive_mode.return_value = expected
        uc = RestoreSystemUseCase(mock_optimizer)
        assert uc.execute() == expected


class TestAnalyzeEnvironmentUseCase:
    def test_validate_delegates(self, mock_optimizer):
        uc = AnalyzeEnvironmentUseCase(mock_optimizer)
        result = uc.validate()
        mock_optimizer.validate_environment.assert_called_once()
        assert result.action == "environment_check"

    def test_detect_game_delegates(self, mock_optimizer):
        uc = AnalyzeEnvironmentUseCase(mock_optimizer)
        result = uc.detect_game()
        mock_optimizer.detect_game.assert_called_once()
        assert result.action == "game_detection"
