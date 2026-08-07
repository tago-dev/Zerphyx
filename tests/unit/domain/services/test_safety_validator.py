"""Testes unitarios para SafetyValidator."""

from domain.services.safety_validator import SafetyValidator
from infrastructure.logging_and_config.settings import POLICY


class TestShippedPolicy:
    def test_shipped_policy_table_passes_validation(self):
        """A tabela realmente enviada em policy.toml e auto-consistente.

        Antes este teste chamava SafetyValidator() sem argumentos e
        dependia de um default vindo da infraestrutura. Agora a policy
        e injetada explicitamente - mesma asercao, sem o acoplamento.
        """
        result = SafetyValidator.from_policy(POLICY).validate()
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
