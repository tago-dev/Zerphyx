"""Tabela de politica de otimizacao — dado puro, sem IO.

O dominio define a *forma* da politica; quem a carrega de `policy.toml`
e a infraestrutura (`infrastructure.logging_and_config.policy_loader`).
Essa separacao e o que permite que v1 (Python) e v2 (Rust) consumam
exatamente a mesma tabela sem divergir — ver MIGRATION.md, Fase 0.

Nao existe `PolicyTable` default. Um validador de seguranca construido
sem politica validaria nada e passaria em tudo (fail-open). Toda
construcao e explicita, por isso.
"""

from dataclasses import dataclass, field

from domain.entities.registry_tweak import RegistryTweak


@dataclass(frozen=True)
class PolicyTable:
    """Conjunto completo de politica consumido pelo dominio."""

    power_plan_high_performance: str
    critical_services: frozenset[str] = field(default_factory=frozenset)
    competitive_tunable_services: tuple[str, ...] = ()
    registry_tweaks: tuple[RegistryTweak, ...] = ()
    game_processes: dict[str, str] = field(default_factory=dict)

    @property
    def direct_registry_tweaks(self) -> tuple[RegistryTweak, ...]:
        """Tweaks aplicaveis diretamente a um caminho fixo do registro.

        Exclui os `per_adapter`, cujo `sub_key` contem `{adapter_guid}` e
        precisa ser expandido por adaptador de rede antes de virar um
        caminho real. Escrever esses literalmente criaria uma chave
        `...\\Interfaces\\{adapter_guid}`.
        """
        return tuple(t for t in self.registry_tweaks if not t.per_adapter)

    @property
    def per_adapter_tweaks(self) -> tuple[RegistryTweak, ...]:
        """Tweaks que precisam ser expandidos por adaptador de rede."""
        return tuple(t for t in self.registry_tweaks if t.per_adapter)

    @property
    def undocumented_tweaks(self) -> tuple[RegistryTweak, ...]:
        """Tweaks sem documentacao oficial atual.

        Usado pela auditoria de procedencia. Nao bloqueia execucao na
        v1 — a Fase 0 preserva o comportamento existente e apenas torna
        o problema visivel.
        """
        return tuple(t for t in self.registry_tweaks if not t.is_documented)

    @property
    def ineffective_tweaks(self) -> tuple[RegistryTweak, ...]:
        """Tweaks verificados como no-op pela documentacao da Microsoft."""
        return tuple(t for t in self.registry_tweaks if not t.is_effective)
