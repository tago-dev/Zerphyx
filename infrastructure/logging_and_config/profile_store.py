"""Repositório para persistência de perfis de otimização dos jogos."""

import json
from pathlib import Path
from typing import Any, Dict
from domain.entities.game_profile import GameProfile
from infrastructure.logging_and_config.settings import (
    get_app_data_dir,
    COMPETITIVE_TUNABLE_SERVICES,
)


class GameProfileStore:
    """Carrega e salva mapeamentos de perfis de jogos e configurações personalizadas."""

    def __init__(self, filepath: Path | None = None) -> None:
        self._filepath = filepath or (get_app_data_dir() / "game_profiles.json")
        self._data: Dict[str, Any] = {}
        self._load()

    def _get_defaults(self) -> Dict[str, Any]:
        return {
            "default_profile": "standard",
            "games": {},
            "custom_profile_settings": {
                "process_priority": True,
                "high_resolution_timer": True,
                "power_plan": True,
                "disable_services": ["SysMain", "WSearch"],
                "registry_tweaks": False,
            },
        }

    def _load(self) -> None:
        if not self._filepath.exists():
            self._data = self._get_defaults()
            self._save()
            return

        try:
            with open(self._filepath, "r", encoding="utf-8") as f:
                self._data = json.load(f)
            # Garantir integridade da estrutura caso campos novos sejam adicionados
            defaults = self._get_defaults()
            for key, val in defaults.items():
                if key not in self._data:
                    self._data[key] = val
        except Exception:
            self._data = self._get_defaults()
            self._save()

    def _save(self) -> None:
        try:
            self._filepath.parent.mkdir(parents=True, exist_ok=True)
            with open(self._filepath, "w", encoding="utf-8") as f:
                json.dump(self._data, f, indent=4, ensure_ascii=False)
        except Exception:
            pass

    def get_default_profile(self) -> str:
        return str(self._data.get("default_profile", "standard"))

    def set_default_profile(self, profile_name: str) -> None:
        self._data["default_profile"] = profile_name
        self._save()

    def get_game_profile(self, exe_name: str) -> str:
        """Busca o perfil mapeado para um executável específico.
        
        Se não houver mapeamento, retorna o perfil padrão global.
        """
        games = self._data.get("games", {})
        return str(games.get(exe_name.lower(), self.get_default_profile()))

    def set_game_profile(self, exe_name: str, profile_name: str) -> None:
        if "games" not in self._data:
            self._data["games"] = {}
        self._data["games"][exe_name.lower()] = profile_name
        self._save()

    def get_custom_profile_settings(self) -> Dict[str, Any]:
        return dict(self._data.get("custom_profile_settings", {}))

    def set_custom_profile_settings(self, settings: Dict[str, Any]) -> None:
        self._data["custom_profile_settings"] = settings
        self._save()

    def get_profile_by_name(self, name: str) -> GameProfile:
        """Retorna uma entidade de domínio GameProfile correspondente ao nome do perfil."""
        name = name.lower()
        if name == "ultra":
            return GameProfile(
                name="ultra",
                process_priority=True,
                high_resolution_timer=True,
                power_plan=True,
                disable_services=list(COMPETITIVE_TUNABLE_SERVICES),
                registry_tweaks=True,
            )
        elif name == "custom":
            custom_settings = self.get_custom_profile_settings()
            return GameProfile(
                name="custom",
                process_priority=custom_settings.get("process_priority", True),
                high_resolution_timer=custom_settings.get("high_resolution_timer", True),
                power_plan=custom_settings.get("power_plan", True),
                disable_services=custom_settings.get("disable_services", []),
                registry_tweaks=custom_settings.get("registry_tweaks", False),
            )
        else:  # standard (default)
            return GameProfile(
                name="standard",
                process_priority=True,
                high_resolution_timer=True,
                power_plan=True,
                disable_services=[],
                registry_tweaks=False,
            )
