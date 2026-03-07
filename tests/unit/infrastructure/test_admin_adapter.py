"""Testes para AdminAdapter."""

import pytest
from unittest.mock import patch, MagicMock

from infrastructure.adapters.windows.admin_adapter import AdminAdapter


@pytest.fixture
def adapter():
    with patch("infrastructure.adapters.windows.admin_adapter.get_logger"):
        return AdminAdapter()


class TestIsAdmin:
    def test_returns_true_when_os_reports_admin(self, adapter):
        with patch("infrastructure.adapters.windows.admin_adapter.ctypes") as mock_ctypes:
            mock_ctypes.windll.shell32.IsUserAnAdmin.return_value = 1
            assert adapter.is_admin() is True

    def test_returns_false_when_not_admin(self, adapter):
        with patch("infrastructure.adapters.windows.admin_adapter.ctypes") as mock_ctypes:
            mock_ctypes.windll.shell32.IsUserAnAdmin.return_value = 0
            assert adapter.is_admin() is False

    def test_returns_false_on_os_error(self, adapter):
        with patch("infrastructure.adapters.windows.admin_adapter.ctypes") as mock_ctypes:
            mock_ctypes.windll.shell32.IsUserAnAdmin.side_effect = OSError("access denied")
            assert adapter.is_admin() is False


class TestCheckAdmin:
    def test_success_when_admin(self, adapter):
        with patch.object(adapter, "is_admin", return_value=True):
            result = adapter.check_admin()
        assert result.success is True
        assert result.action == "admin_check"

    def test_failure_when_not_admin(self, adapter):
        with patch.object(adapter, "is_admin", return_value=False):
            result = adapter.check_admin()
        assert result.success is False
        assert result.action == "admin_check"
        assert "administrator" in result.message.lower()
