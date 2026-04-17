"""Testes unitarios para SafetyValidator."""

from domain.services.safety_validator import SafetyValidator


class TestSafetyValidatorDefaults:
    def test_default_configuration_passes(self):
        result = SafetyValidator().validate()
        assert result.success is True
        assert result.action == "safety_check"


class TestCriticalServiceProtection:
    def test_critical_service_in_competitive_profile_is_rejected(self):
        validator = SafetyValidator(
            critical_services={"WinDefend"},
            competitive_services=("WinDefend", "SysMain"),
            registry_tweaks=(),
        )
        result = validator.validate()
        assert result.success is False
        assert "WinDefend" in result.message

    def test_case_insensitive_match(self):
        validator = SafetyValidator(
            critical_services={"windefend"},
            competitive_services=("WINDEFEND",),
            registry_tweaks=(),
        )
        assert validator.validate().success is False

    def test_safe_services_pass(self):
        validator = SafetyValidator(
            critical_services={"WinDefend"},
            competitive_services=("SysMain", "WSearch"),
            registry_tweaks=(),
        )
        assert validator.validate().success is True


class TestRegistryProtection:
    def test_bcd_path_is_rejected(self):
        validator = SafetyValidator(
            critical_services=set(),
            competitive_services=(),
            registry_tweaks=(
                ("HKLM", r"BCD00000000\Objects", "AnyValue", 1, "REG_DWORD"),
            ),
        )
        result = validator.validate()
        assert result.success is False
        assert "BCD" in result.message or "bcd" in result.message.lower()

    def test_defender_path_is_rejected(self):
        validator = SafetyValidator(
            critical_services=set(),
            competitive_services=(),
            registry_tweaks=(
                (
                    "HKLM",
                    r"SOFTWARE\Policies\Microsoft\Windows Defender",
                    "DisableAntiSpyware",
                    1,
                    "REG_DWORD",
                ),
            ),
        )
        assert validator.validate().success is False

    def test_anticheat_path_is_rejected(self):
        validator = SafetyValidator(
            critical_services=set(),
            competitive_services=(),
            registry_tweaks=(
                (
                    "HKLM",
                    r"SYSTEM\CurrentControlSet\Services\EasyAntiCheat",
                    "Start",
                    4,
                    "REG_DWORD",
                ),
            ),
        )
        assert validator.validate().success is False

    def test_malformed_tweak_is_rejected(self):
        validator = SafetyValidator(
            critical_services=set(),
            competitive_services=(),
            registry_tweaks=(("HKLM",),),
        )
        result = validator.validate()
        assert result.success is False
        assert "malformed" in result.message.lower()
