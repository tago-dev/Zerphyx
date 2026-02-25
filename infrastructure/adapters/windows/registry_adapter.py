"""Adapter Windows para ajustes de registro."""

import winreg
from typing import Any

from infrastructure.logging_and_config import get_logger
from infrastructure.logging_and_config.settings import OptimizationResult, REGISTRY_TWEAKS

_HIVES = {
    "HKEY_LOCAL_MACHINE": winreg.HKEY_LOCAL_MACHINE,
    "HKEY_CURRENT_USER": winreg.HKEY_CURRENT_USER,
}

_VALUE_TYPES = {
    "REG_DWORD": winreg.REG_DWORD,
    "REG_SZ": winreg.REG_SZ,
}


class RegistryAdapter:
    """Aplica tweaks documentados com rollback completo."""

    def __init__(self) -> None:
        self._logger = get_logger()
        self._original_values: dict[str, dict[str, Any]] = {}

    def _make_key(self, hive: str, sub_key: str, value_name: str) -> str:
        return f"{hive}|{sub_key}|{value_name}"

    def apply_competitive_tweaks(self) -> list[OptimizationResult]:
        results: list[OptimizationResult] = []

        for hive_name, sub_key, value_name, new_value, value_type in REGISTRY_TWEAKS:
            key_id = self._make_key(hive_name, sub_key, value_name)
            hive = _HIVES[hive_name]
            reg_type = _VALUE_TYPES[value_type]

            try:
                existed = False
                original_value: Any = None
                original_type: int = reg_type

                try:
                    with winreg.OpenKey(hive, sub_key, 0, winreg.KEY_READ) as read_key:
                        original_value, original_type = winreg.QueryValueEx(
                            read_key, value_name
                        )
                        existed = True
                except FileNotFoundError:
                    existed = False

                self._original_values[key_id] = {
                    "hive": hive_name,
                    "sub_key": sub_key,
                    "value_name": value_name,
                    "existed": existed,
                    "value": original_value,
                    "reg_type": int(original_type),
                }

                with winreg.CreateKeyEx(hive, sub_key, 0, winreg.KEY_SET_VALUE) as key:
                    winreg.SetValueEx(key, value_name, 0, reg_type, new_value)

                self._logger.log_modification(
                    f"Registry ({sub_key}\\{value_name})",
                    str(original_value if existed else "<missing>"),
                    str(new_value),
                )
                results.append(
                    OptimizationResult(
                        success=True,
                        action="registry_tweak_apply",
                        message=f"Applied {value_name} in {sub_key}",
                        original_value=original_value if existed else None,
                        new_value=new_value,
                    )
                )
            except Exception as exc:
                self._logger.error(f"Failed registry tweak {key_id}: {exc}")
                results.append(
                    OptimizationResult(
                        success=False,
                        action="registry_tweak_apply",
                        message=f"Failed to apply {value_name} in {sub_key}: {exc}",
                    )
                )

        if not results:
            results.append(
                OptimizationResult(
                    success=True,
                    action="registry_tweak_apply",
                    message="No registry tweaks configured.",
                    new_value="noop",
                )
            )
        return results

    def restore_defaults(self) -> list[OptimizationResult]:
        results: list[OptimizationResult] = []
        if not self._original_values:
            return [
                OptimizationResult(
                    success=True,
                    action="registry_restore",
                    message="No registry changes to restore.",
                    new_value="noop",
                )
            ]

        for key_id, meta in list(self._original_values.items()):
            hive = _HIVES[meta["hive"]]
            sub_key = str(meta["sub_key"])
            value_name = str(meta["value_name"])
            existed = bool(meta["existed"])
            original_value = meta["value"]
            original_type = int(meta["reg_type"])

            try:
                with winreg.CreateKeyEx(hive, sub_key, 0, winreg.KEY_SET_VALUE) as key:
                    if existed:
                        winreg.SetValueEx(key, value_name, 0, original_type, original_value)
                        self._logger.log_restoration(
                            f"Registry ({sub_key}\\{value_name})",
                            str(original_value),
                        )
                    else:
                        try:
                            winreg.DeleteValue(key, value_name)
                            self._logger.log_restoration(
                                f"Registry ({sub_key}\\{value_name})",
                                "<removed>",
                            )
                        except FileNotFoundError:
                            pass

                results.append(
                    OptimizationResult(
                        success=True,
                        action="registry_restore",
                        message=f"Restored {value_name} in {sub_key}",
                    )
                )
                del self._original_values[key_id]
            except Exception as exc:
                self._logger.error(f"Failed registry restore {key_id}: {exc}")
                results.append(
                    OptimizationResult(
                        success=False,
                        action="registry_restore",
                        message=f"Failed to restore {value_name} in {sub_key}: {exc}",
                    )
                )

        return results

    def snapshot_state(self) -> dict[str, object]:
        values: dict[str, dict[str, Any]] = {}
        for hive_name, sub_key, value_name, _new_value, value_type in REGISTRY_TWEAKS:
            key_id = self._make_key(hive_name, sub_key, value_name)
            hive = _HIVES[hive_name]
            reg_type = _VALUE_TYPES[value_type]
            existed = False
            original_value: Any = None
            original_type: int = reg_type
            try:
                with winreg.OpenKey(hive, sub_key, 0, winreg.KEY_READ) as read_key:
                    original_value, original_type = winreg.QueryValueEx(read_key, value_name)
                    existed = True
            except FileNotFoundError:
                existed = False
            values[key_id] = {
                "hive": hive_name,
                "sub_key": sub_key,
                "value_name": value_name,
                "existed": existed,
                "value": original_value,
                "reg_type": int(original_type),
            }
        return {"values": values}

    def restore_from_snapshot(self, snapshot: dict[str, object]) -> list[OptimizationResult]:
        values = snapshot.get("values", snapshot.get("original_values", {}))
        if isinstance(values, dict):
            self._original_values = values
        return self.restore_defaults()
