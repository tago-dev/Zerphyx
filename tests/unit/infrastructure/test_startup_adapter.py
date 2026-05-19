"""Unit tests for StartupAdapter."""

import sys
from pathlib import Path
from unittest.mock import MagicMock, patch
import pytest

from infrastructure.adapters.windows.startup_adapter import StartupAdapter
from infrastructure.logging_and_config.settings import OptimizationResult


class TestStartupAdapter:
    @patch("infrastructure.adapters.windows.startup_adapter.winreg")
    def test_is_enabled_true(self, mock_winreg):
        if mock_winreg is None:
            pytest.skip("winreg not available")
            
        adapter = StartupAdapter()
        mock_key = MagicMock()
        mock_winreg.OpenKey.return_value.__enter__.return_value = mock_key
        mock_winreg.QueryValueEx.return_value = ("some_cmd --minimized", 1)

        assert adapter.is_enabled() is True
        mock_winreg.OpenKey.assert_called_once_with(
            mock_winreg.HKEY_CURRENT_USER, adapter.REG_PATH, 0, mock_winreg.KEY_READ
        )
        mock_winreg.QueryValueEx.assert_called_once_with(mock_key, adapter.KEY_NAME)

    @patch("infrastructure.adapters.windows.startup_adapter.winreg")
    def test_is_enabled_false_on_not_found(self, mock_winreg):
        if mock_winreg is None:
            pytest.skip("winreg not available")
            
        adapter = StartupAdapter()
        mock_winreg.OpenKey.return_value.__enter__.side_effect = FileNotFoundError()

        assert adapter.is_enabled() is False

    @patch("infrastructure.adapters.windows.startup_adapter.winreg")
    def test_enable_success(self, mock_winreg):
        if mock_winreg is None:
            pytest.skip("winreg not available")
            
        adapter = StartupAdapter()
        mock_key = MagicMock()
        mock_winreg.OpenKey.return_value.__enter__.return_value = mock_key

        result = adapter.enable()
        assert result.success is True
        assert "enabled" in result.message.lower()
        mock_winreg.SetValueEx.assert_called_once()

    @patch("infrastructure.adapters.windows.startup_adapter.winreg")
    def test_disable_success(self, mock_winreg):
        if mock_winreg is None:
            pytest.skip("winreg not available")
            
        adapter = StartupAdapter()
        mock_key = MagicMock()
        mock_winreg.OpenKey.return_value.__enter__.return_value = mock_key

        result = adapter.disable()
        assert result.success is True
        assert "disabled" in result.message.lower()
        mock_winreg.DeleteValue.assert_called_once_with(mock_key, adapter.KEY_NAME)

    @patch("infrastructure.adapters.windows.startup_adapter.winreg", None)
    def test_non_windows_fallback(self):
        adapter = StartupAdapter()
        assert adapter.is_enabled() is False
        assert adapter.enable().success is False
        assert adapter.disable().success is False
