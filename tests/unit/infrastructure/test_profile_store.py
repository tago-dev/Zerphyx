"""Unit tests for GameProfileStore."""

import json
from pathlib import Path
from tempfile import TemporaryDirectory
import pytest

from domain.entities.game_profile import GameProfile
from infrastructure.logging_and_config.profile_store import GameProfileStore


class TestGameProfileStore:
    @pytest.fixture
    def temp_file(self):
        with TemporaryDirectory() as tmpdir:
            yield Path(tmpdir) / "game_profiles.json"

    def test_initialization_creates_default_file(self, temp_file):
        assert not temp_file.exists()
        store = GameProfileStore(filepath=temp_file)
        assert temp_file.exists()
        assert store.get_default_profile() == "standard"

    def test_get_and_set_default_profile(self, temp_file):
        store = GameProfileStore(filepath=temp_file)
        store.set_default_profile("ultra")
        assert store.get_default_profile() == "ultra"

        # Reload store to test persistence
        store2 = GameProfileStore(filepath=temp_file)
        assert store2.get_default_profile() == "ultra"

    def test_get_and_set_game_profile(self, temp_file):
        store = GameProfileStore(filepath=temp_file)
        
        # Non-existent game should fall back to default profile
        assert store.get_game_profile("cs2.exe") == "standard"

        store.set_game_profile("cs2.exe", "ultra")
        assert store.get_game_profile("cs2.exe") == "ultra"
        # Test case-insensitivity
        assert store.get_game_profile("CS2.EXE") == "ultra"

    def test_get_custom_profile_settings(self, temp_file):
        store = GameProfileStore(filepath=temp_file)
        settings = store.get_custom_profile_settings()
        assert settings.get("process_priority") is True

        new_settings = {
            "process_priority": False,
            "high_resolution_timer": False,
            "power_plan": True,
            "disable_services": ["SysMain"],
            "registry_tweaks": True,
        }
        store.set_custom_profile_settings(new_settings)
        assert store.get_custom_profile_settings() == new_settings

    def test_get_profile_by_name_standard(self, temp_file):
        store = GameProfileStore(filepath=temp_file)
        profile = store.get_profile_by_name("standard")
        assert isinstance(profile, GameProfile)
        assert profile.name == "standard"
        assert profile.process_priority is True
        assert profile.registry_tweaks is False
        assert len(profile.disable_services) == 0

    def test_get_profile_by_name_ultra(self, temp_file):
        store = GameProfileStore(filepath=temp_file)
        profile = store.get_profile_by_name("ultra")
        assert isinstance(profile, GameProfile)
        assert profile.name == "ultra"
        assert profile.registry_tweaks is True
        assert len(profile.disable_services) > 0

    def test_get_profile_by_name_custom(self, temp_file):
        store = GameProfileStore(filepath=temp_file)
        custom_settings = {
            "process_priority": True,
            "high_resolution_timer": False,
            "power_plan": True,
            "disable_services": ["DummyService"],
            "registry_tweaks": True,
        }
        store.set_custom_profile_settings(custom_settings)

        profile = store.get_profile_by_name("custom")
        assert isinstance(profile, GameProfile)
        assert profile.name == "custom"
        assert profile.process_priority is True
        assert profile.high_resolution_timer is False
        assert profile.disable_services == ["DummyService"]
        assert profile.registry_tweaks is True
