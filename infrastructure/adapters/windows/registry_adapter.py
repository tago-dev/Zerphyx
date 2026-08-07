"""Adapter Windows para ajustes de registro."""

import winreg
from typing import Any

from infrastructure.logging_and_config import get_logger
from infrastructure.logging_and_config.settings import (
    NAGLE_TWEAKS,
    OptimizationResult,
    REGISTRY_TWEAKS,
)

_HIVES = {
    "HKEY_LOCAL_MACHINE": winreg.HKEY_LOCAL_MACHINE,
    "HKEY_CURRENT_USER": winreg.HKEY_CURRENT_USER,
}

_VALUE_TYPES = {
    "REG_DWORD": winreg.REG_DWORD,
    "REG_SZ": winreg.REG_SZ,
}

_NAGLE_BASE = r"SYSTEM\CurrentControlSet\Services\Tcpip\Parameters\Interfaces"

# Derivado de policy.toml (`per_adapter = true`) em vez de hardcoded, para
# que a tabela canonica seja de fato a unica fonte de verdade.
_NAGLE_VALUES = tuple(
    (tweak.value_name, tweak.value, _VALUE_TYPES[tweak.value_type])
    for tweak in NAGLE_TWEAKS
)


class RegistryAdapter:
    """Aplica tweaks documentados com rollback completo."""

    def __init__(self) -> None:
        self._logger = get_logger()
        self._original_values: dict[str, dict[str, Any]] = {}
        self._nagle_originals: dict[str, dict[str, Any]] = {}

    def _make_key(self, hive: str, sub_key: str, value_name: str) -> str:
        return f"{hive}|{sub_key}|{value_name}"

    def _adapter_has_active_ip(self, hive: int, guid: str) -> bool:
        """Retorna True se o adaptador tem IP estatico ou DHCP atribuido.

        Considera ativo quando `IPAddress` (REG_MULTI_SZ/REG_SZ) ou
        `DhcpIPAddress` contem um endereco diferente de vazio e diferente
        de "0.0.0.0". Isso evita aplicar tweaks de rede em adaptadores
        virtuais/desconectados (Hyper-V, VPN inativa, Loopback, etc.).
        """
        sub_key = f"{_NAGLE_BASE}\\{guid}"
        try:
            with winreg.OpenKey(hive, sub_key, 0, winreg.KEY_READ) as rk:
                for value_name in ("IPAddress", "DhcpIPAddress"):
                    try:
                        raw, _ = winreg.QueryValueEx(rk, value_name)
                    except FileNotFoundError:
                        continue
                    candidates = raw if isinstance(raw, (list, tuple)) else [raw]
                    for ip in candidates:
                        if isinstance(ip, str) and ip and ip != "0.0.0.0":
                            return True
        except Exception:
            return False
        return False

    def _apply_nagle_tweaks(self) -> list[OptimizationResult]:
        results: list[OptimizationResult] = []
        hive = winreg.HKEY_LOCAL_MACHINE

        try:
            with winreg.OpenKey(hive, _NAGLE_BASE, 0, winreg.KEY_READ) as base_key:
                index = 0
                adapter_guids: list[str] = []
                while True:
                    try:
                        adapter_guids.append(winreg.EnumKey(base_key, index))
                        index += 1
                    except OSError:
                        break
        except Exception as exc:
            self._logger.error(f"Failed to enumerate network adapters: {exc}")
            results.append(
                OptimizationResult(
                    success=True,
                    action="nagle_tweak_apply",
                    message=f"Skipped Nagle tweaks — could not enumerate adapters: {exc}",
                    new_value="noop",
                )
            )
            return results

        active_guids = [g for g in adapter_guids if self._adapter_has_active_ip(hive, g)]
        skipped = len(adapter_guids) - len(active_guids)
        if skipped:
            self._logger.info(
                f"Nagle: skipping {skipped} adapter(s) without active IP"
            )

        if not active_guids:
            results.append(
                OptimizationResult(
                    success=True,
                    action="nagle_tweak_apply",
                    message="Skipped Nagle tweaks — no adapter with active IP",
                    new_value="noop",
                )
            )
            return results

        applied = 0
        for guid in active_guids:
            sub_key = f"{_NAGLE_BASE}\\{guid}"
            for value_name, new_val, reg_type in _NAGLE_VALUES:
                nagle_key = f"{guid}|{value_name}"
                original_value: Any = None
                existed = False
                try:
                    with winreg.OpenKey(hive, sub_key, 0, winreg.KEY_READ) as rk:
                        try:
                            original_value, _ = winreg.QueryValueEx(rk, value_name)
                            existed = True
                        except FileNotFoundError:
                            existed = False
                except Exception:
                    pass

                self._nagle_originals[nagle_key] = {
                    "guid": guid,
                    "sub_key": sub_key,
                    "value_name": value_name,
                    "existed": existed,
                    "value": original_value,
                    "reg_type": int(reg_type),
                }

                try:
                    with winreg.OpenKey(hive, sub_key, 0, winreg.KEY_SET_VALUE) as wk:
                        winreg.SetValueEx(wk, value_name, 0, reg_type, new_val)
                    self._logger.log_modification(
                        f"Registry (Nagle {guid}\\{value_name})",
                        str(original_value if existed else "<missing>"),
                        str(new_val),
                    )
                    applied += 1
                except Exception as exc:
                    self._logger.warning(f"Nagle tweak skipped for {guid}\\{value_name}: {exc}")

        results.append(
            OptimizationResult(
                success=True,
                action="nagle_tweak_apply",
                message=f"Nagle algorithm disabled on {applied // len(_NAGLE_VALUES)} adapter(s)",
                new_value=applied,
            )
        )
        return results

    def _restore_nagle_tweaks(self) -> list[OptimizationResult]:
        if not self._nagle_originals:
            return []

        results: list[OptimizationResult] = []
        hive = winreg.HKEY_LOCAL_MACHINE

        for nagle_key, meta in list(self._nagle_originals.items()):
            sub_key = str(meta["sub_key"])
            value_name = str(meta["value_name"])
            existed = bool(meta["existed"])
            original_value = meta["value"]
            original_type = int(meta["reg_type"])

            try:
                with winreg.OpenKey(hive, sub_key, 0, winreg.KEY_SET_VALUE) as wk:
                    if existed:
                        winreg.SetValueEx(wk, value_name, 0, original_type, original_value)
                        self._logger.log_restoration(
                            f"Registry (Nagle {meta['guid']}\\{value_name})",
                            str(original_value),
                        )
                    else:
                        try:
                            winreg.DeleteValue(wk, value_name)
                            self._logger.log_restoration(
                                f"Registry (Nagle {meta['guid']}\\{value_name})",
                                "<removed>",
                            )
                        except FileNotFoundError:
                            pass
                del self._nagle_originals[nagle_key]
            except Exception as exc:
                self._logger.warning(f"Nagle restore skipped for {sub_key}\\{value_name}: {exc}")
                results.append(
                    OptimizationResult(
                        success=True,
                        action="nagle_restore",
                        message=f"Nagle restore skipped for {value_name} ({exc})",
                        new_value="partial",
                    )
                )

        results.append(
            OptimizationResult(
                success=True,
                action="nagle_restore",
                message="Nagle algorithm settings restored",
            )
        )
        return results

    def apply_competitive_tweaks(self) -> list[OptimizationResult]:
        results: list[OptimizationResult] = []

        for tweak in REGISTRY_TWEAKS:
            hive_name = tweak.hive
            sub_key = tweak.sub_key
            value_name = tweak.value_name
            new_value = tweak.value
            value_type = tweak.value_type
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

        results.extend(self._apply_nagle_tweaks())
        return results

    def restore_defaults(self) -> list[OptimizationResult]:
        results: list[OptimizationResult] = []
        if not self._original_values and not self._nagle_originals:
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

        results.extend(self._restore_nagle_tweaks())
        return results

    def snapshot_state(self) -> dict[str, object]:
        values: dict[str, dict[str, Any]] = {}
        for tweak in REGISTRY_TWEAKS:
            hive_name = tweak.hive
            sub_key = tweak.sub_key
            value_name = tweak.value_name
            value_type = tweak.value_type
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
