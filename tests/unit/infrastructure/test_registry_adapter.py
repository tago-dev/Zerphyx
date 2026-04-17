"""Testes para RegistryAdapter."""

import winreg
import pytest
from unittest.mock import patch, MagicMock, call

from infrastructure.adapters.windows.registry_adapter import RegistryAdapter


@pytest.fixture
def adapter():
    with patch("infrastructure.adapters.windows.registry_adapter.get_logger"):
        return RegistryAdapter()


def _patch_winreg(**kwargs):
    """Helper para patch de winreg dentro de registry_adapter."""
    return patch("infrastructure.adapters.windows.registry_adapter.winreg", **kwargs)


class TestApplyCompetitiveTweaks:
    def test_applies_all_tweaks_successfully(self, adapter):
        mock_key = MagicMock()
        mock_winreg = MagicMock()
        mock_winreg.HKEY_LOCAL_MACHINE = winreg.HKEY_LOCAL_MACHINE
        mock_winreg.HKEY_CURRENT_USER = winreg.HKEY_CURRENT_USER
        mock_winreg.REG_DWORD = winreg.REG_DWORD
        mock_winreg.REG_SZ = winreg.REG_SZ
        mock_winreg.KEY_READ = winreg.KEY_READ
        mock_winreg.KEY_SET_VALUE = winreg.KEY_SET_VALUE
        mock_winreg.OpenKey.return_value.__enter__ = lambda s: mock_key
        mock_winreg.OpenKey.return_value.__exit__ = MagicMock(return_value=False)
        mock_winreg.QueryValueEx.return_value = (0, winreg.REG_DWORD)
        mock_winreg.CreateKeyEx.return_value.__enter__ = lambda s: mock_key
        mock_winreg.CreateKeyEx.return_value.__exit__ = MagicMock(return_value=False)
        mock_winreg.EnumKey.side_effect = OSError  # no adapters for Nagle

        with _patch_winreg() as mwreg:
            mwreg.HKEY_LOCAL_MACHINE = winreg.HKEY_LOCAL_MACHINE
            mwreg.HKEY_CURRENT_USER = winreg.HKEY_CURRENT_USER
            mwreg.REG_DWORD = winreg.REG_DWORD
            mwreg.REG_SZ = winreg.REG_SZ
            mwreg.KEY_READ = winreg.KEY_READ
            mwreg.KEY_SET_VALUE = winreg.KEY_SET_VALUE
            mwreg.OpenKey.return_value.__enter__ = lambda s: mock_key
            mwreg.OpenKey.return_value.__exit__ = MagicMock(return_value=False)
            mwreg.QueryValueEx.return_value = (0, winreg.REG_DWORD)
            mwreg.CreateKeyEx.return_value.__enter__ = lambda s: mock_key
            mwreg.CreateKeyEx.return_value.__exit__ = MagicMock(return_value=False)
            mwreg.EnumKey.side_effect = OSError

            results = adapter.apply_competitive_tweaks()

        tweak_results = [r for r in results if r.action == "registry_tweak_apply"]
        assert len(tweak_results) > 0
        assert all(r.success for r in tweak_results)

    def test_missing_key_is_handled(self, adapter):
        mock_write_key = MagicMock()
        with _patch_winreg() as mwreg:
            mwreg.HKEY_LOCAL_MACHINE = winreg.HKEY_LOCAL_MACHINE
            mwreg.HKEY_CURRENT_USER = winreg.HKEY_CURRENT_USER
            mwreg.REG_DWORD = winreg.REG_DWORD
            mwreg.REG_SZ = winreg.REG_SZ
            mwreg.KEY_READ = winreg.KEY_READ
            mwreg.KEY_SET_VALUE = winreg.KEY_SET_VALUE
            mwreg.OpenKey.side_effect = FileNotFoundError
            mwreg.CreateKeyEx.return_value.__enter__ = lambda s: mock_write_key
            mwreg.CreateKeyEx.return_value.__exit__ = MagicMock(return_value=False)
            mwreg.EnumKey.side_effect = OSError

            results = adapter.apply_competitive_tweaks()

        tweak_results = [r for r in results if r.action == "registry_tweak_apply"]
        assert len(tweak_results) > 0
        assert all(r.success for r in tweak_results)
        assert all(r.original_value is None for r in tweak_results)


class TestRestoreDefaults:
    def test_nothing_to_restore(self, adapter):
        results = adapter.restore_defaults()
        assert len(results) == 1
        assert results[0].new_value == "noop"

    def test_restores_existing_value(self, adapter):
        adapter._original_values["HKEY_LOCAL_MACHINE|some\\key|ValueName"] = {
            "hive": "HKEY_LOCAL_MACHINE",
            "sub_key": "some\\key",
            "value_name": "ValueName",
            "existed": True,
            "value": 0,
            "reg_type": winreg.REG_DWORD,
        }
        mock_key = MagicMock()
        with _patch_winreg() as mwreg:
            mwreg.HKEY_LOCAL_MACHINE = winreg.HKEY_LOCAL_MACHINE
            mwreg.HKEY_CURRENT_USER = winreg.HKEY_CURRENT_USER
            mwreg.KEY_SET_VALUE = winreg.KEY_SET_VALUE
            mwreg.CreateKeyEx.return_value.__enter__ = lambda s: mock_key
            mwreg.CreateKeyEx.return_value.__exit__ = MagicMock(return_value=False)

            results = adapter.restore_defaults()

        assert any(r.action == "registry_restore" and r.success for r in results)
        assert len(adapter._original_values) == 0

    def test_deletes_value_that_did_not_exist(self, adapter):
        adapter._original_values["HKEY_LOCAL_MACHINE|k|v"] = {
            "hive": "HKEY_LOCAL_MACHINE",
            "sub_key": "k",
            "value_name": "v",
            "existed": False,
            "value": None,
            "reg_type": winreg.REG_DWORD,
        }
        mock_key = MagicMock()
        with _patch_winreg() as mwreg:
            mwreg.HKEY_LOCAL_MACHINE = winreg.HKEY_LOCAL_MACHINE
            mwreg.HKEY_CURRENT_USER = winreg.HKEY_CURRENT_USER
            mwreg.KEY_SET_VALUE = winreg.KEY_SET_VALUE
            mwreg.CreateKeyEx.return_value.__enter__ = lambda s: mock_key
            mwreg.CreateKeyEx.return_value.__exit__ = MagicMock(return_value=False)
            mwreg.DeleteValue.side_effect = FileNotFoundError

            results = adapter.restore_defaults()

        assert any(r.action == "registry_restore" and r.success for r in results)


class TestNagleTweaks:
    def test_nagle_skipped_when_no_adapter_has_ip(self, adapter):
        mock_key = MagicMock()

        def enum_side_effect(key, index):
            guids = ["{GUID-1}", "{GUID-2}"]
            if index < len(guids):
                return guids[index]
            raise OSError

        with _patch_winreg() as mwreg:
            mwreg.HKEY_LOCAL_MACHINE = winreg.HKEY_LOCAL_MACHINE
            mwreg.REG_DWORD = winreg.REG_DWORD
            mwreg.KEY_READ = winreg.KEY_READ
            mwreg.KEY_SET_VALUE = winreg.KEY_SET_VALUE
            mwreg.OpenKey.return_value.__enter__ = lambda s: mock_key
            mwreg.OpenKey.return_value.__exit__ = MagicMock(return_value=False)
            mwreg.QueryValueEx.side_effect = FileNotFoundError
            mwreg.EnumKey.side_effect = enum_side_effect

            results = adapter._apply_nagle_tweaks()

        nagle = next(r for r in results if r.action == "nagle_tweak_apply")
        assert nagle.success is True
        assert nagle.new_value == "noop"
        assert "no adapter with active IP" in nagle.message

    def test_nagle_applied_only_to_adapters_with_active_ip(self, adapter):
        mock_key = MagicMock()
        guids = ["{ACTIVE}", "{INACTIVE}"]

        def enum_side_effect(key, index):
            if index < len(guids):
                return guids[index]
            raise OSError

        def query_side_effect(key, value_name):
            # key mock does not distinguish subkeys; use a counter via closure
            calls = query_side_effect.calls
            query_side_effect.calls = calls + 1
            # First adapter probe: IPAddress -> active IP
            # Second adapter probe: both missing
            return query_side_effect.responses[(calls, value_name)]

        query_side_effect.calls = 0
        # Ordem de chamadas no _adapter_has_active_ip: primeiro ACTIVE,
        # depois INACTIVE. Para ACTIVE retornamos IP valido em IPAddress.
        query_side_effect.responses = {}

        def open_key_side_effect(hive, sub_key, *_args, **_kwargs):
            open_key_side_effect.current_guid = (
                "{ACTIVE}" if "{ACTIVE}" in sub_key else
                "{INACTIVE}" if "{INACTIVE}" in sub_key else
                None
            )
            ctx = MagicMock()
            ctx.__enter__ = lambda s: mock_key
            ctx.__exit__ = MagicMock(return_value=False)
            return ctx

        open_key_side_effect.current_guid = None

        def query(key, value_name):
            guid = open_key_side_effect.current_guid
            if guid == "{ACTIVE}" and value_name == "IPAddress":
                return (["192.168.1.10"], winreg.REG_MULTI_SZ)
            raise FileNotFoundError

        with _patch_winreg() as mwreg:
            mwreg.HKEY_LOCAL_MACHINE = winreg.HKEY_LOCAL_MACHINE
            mwreg.REG_DWORD = winreg.REG_DWORD
            mwreg.REG_MULTI_SZ = winreg.REG_MULTI_SZ
            mwreg.KEY_READ = winreg.KEY_READ
            mwreg.KEY_SET_VALUE = winreg.KEY_SET_VALUE
            mwreg.OpenKey.side_effect = open_key_side_effect
            mwreg.QueryValueEx.side_effect = query
            mwreg.EnumKey.side_effect = enum_side_effect

            results = adapter._apply_nagle_tweaks()

        nagle = next(r for r in results if r.action == "nagle_tweak_apply")
        assert nagle.success is True
        # Apenas o adaptador ACTIVE teve 2 valores gravados.
        assert nagle.new_value == 2
        # E snapshot tem originals apenas do adaptador ativo.
        assert all("{ACTIVE}" in k for k in adapter._nagle_originals.keys())

    def test_nagle_enumeration_failure_returns_noop(self, adapter):
        with _patch_winreg() as mwreg:
            mwreg.HKEY_LOCAL_MACHINE = winreg.HKEY_LOCAL_MACHINE
            mwreg.KEY_READ = winreg.KEY_READ
            mwreg.OpenKey.side_effect = Exception("access denied")

            results = adapter._apply_nagle_tweaks()

        assert results[0].new_value == "noop"
        assert results[0].success is True

    def test_nagle_restore_empty_does_nothing(self, adapter):
        results = adapter._restore_nagle_tweaks()
        assert results == []
