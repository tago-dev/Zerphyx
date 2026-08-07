"""Carrega a tabela de politica canonica de `policy/policy.toml`.

Este e o unico lugar do sistema que le a politica do disco. O dominio
recebe uma `PolicyTable` ja montada e nunca toca em arquivos — ver
ARCHITECTURE.md, regra de direcao de dependencia.

Usa `tomllib` (stdlib desde Python 3.11), portanto nao adiciona
dependencia. Na v2 o equivalente e `toml++` em `zerphyx-platform`.
"""

from __future__ import annotations

import tomllib
from pathlib import Path

from domain.entities.policy_table import PolicyTable
from domain.entities.registry_tweak import Effect, Provenance, RegistryTweak

# policy/policy.toml, a partir de infrastructure/logging_and_config/
_POLICY_PATH = Path(__file__).resolve().parents[2] / "policy" / "policy.toml"

_SUPPORTED_SCHEMA = 1


class PolicyError(RuntimeError):
    """A politica esta ausente, malformada ou em versao incompativel.

    Falha fechada: sem politica valida nao ha otimizacao segura, entao
    isto nunca e degradado para um default silencioso.
    """


def _parse_tweak(raw: dict, index: int) -> RegistryTweak:
    try:
        hive = raw["hive"]
        sub_key = raw["sub_key"]
        value_name = raw["value_name"]
        value = raw["value"]
        value_type = raw["value_type"]
        provenance = raw["provenance"]
    except KeyError as exc:
        raise PolicyError(
            f"registry_tweaks[{index}] esta sem o campo obrigatorio {exc}"
        ) from exc

    try:
        parsed_provenance = Provenance(provenance)
    except ValueError as exc:
        raise PolicyError(
            f"registry_tweaks[{index}] ({value_name}) tem provenance invalida: "
            f"{provenance!r}"
        ) from exc

    try:
        parsed_effect = Effect(raw.get("effect", Effect.ACTIVE.value))
    except ValueError as exc:
        raise PolicyError(
            f"registry_tweaks[{index}] ({value_name}) tem effect invalido: "
            f"{raw.get('effect')!r}"
        ) from exc

    return RegistryTweak(
        hive=hive,
        sub_key=sub_key,
        value_name=value_name,
        value=value,
        value_type=value_type,
        provenance=parsed_provenance,
        effect=parsed_effect,
        doc=raw.get("doc", ""),
        note=raw.get("note", "").strip(),
        per_adapter=bool(raw.get("per_adapter", False)),
    )


def load_policy(path: Path | str | None = None) -> PolicyTable:
    """Le e valida `policy.toml`, devolvendo uma `PolicyTable` de dominio."""
    policy_path = Path(path) if path is not None else _POLICY_PATH

    if not policy_path.exists():
        raise PolicyError(f"policy.toml nao encontrado em {policy_path}")

    try:
        with policy_path.open("rb") as handle:
            raw = tomllib.load(handle)
    except tomllib.TOMLDecodeError as exc:
        raise PolicyError(f"policy.toml malformado: {exc}") from exc

    schema = raw.get("schema_version")
    if schema != _SUPPORTED_SCHEMA:
        raise PolicyError(
            f"schema_version {schema!r} nao suportado "
            f"(esperado {_SUPPORTED_SCHEMA})"
        )

    try:
        high_performance_guid = raw["power"]["high_performance_guid"]
    except KeyError as exc:
        raise PolicyError(f"policy.toml sem [power].{exc}") from exc

    services = raw.get("services", {})
    tweaks = tuple(
        _parse_tweak(entry, i)
        for i, entry in enumerate(raw.get("registry_tweaks", []))
    )

    return PolicyTable(
        power_plan_high_performance=high_performance_guid,
        critical_services=frozenset(services.get("critical", ())),
        competitive_tunable_services=tuple(services.get("competitive_tunable", ())),
        registry_tweaks=tweaks,
        game_processes=dict(raw.get("games", {})),
    )
