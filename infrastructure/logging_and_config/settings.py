"""Configuracoes e estruturas compartilhadas da aplicacao.

A tabela de politica (tweaks, servicos, jogos) NAO mora mais aqui: ela
e carregada de `policy/policy.toml` pelo `policy_loader`, para que v1
(Python) e v2 (Rust) consumam exatamente a mesma fonte. Ver MIGRATION.md
Fase 0.

Os nomes publicos deste modulo sao preservados por compatibilidade —
264 referencias em 48 arquivos dependem deles.
"""

import os
from pathlib import Path

from domain.entities.action_result import OptimizationResult
from domain.entities.policy_table import PolicyTable
from infrastructure.logging_and_config.policy_loader import load_policy


APP_NAME = "Zerphyx"
APP_VERSION = "0.1.0"
APP_TAGLINE = "Domine cada frame."

# Politica canonica, carregada uma vez na importacao. Falha fechada:
# se `policy.toml` estiver ausente ou invalido, a aplicacao nao sobe.
POLICY: PolicyTable = load_policy()

GAME_PROCESSES: dict[str, str] = POLICY.game_processes

POWER_PLAN_HIGH_PERFORMANCE: str = POLICY.power_plan_high_performance

CRITICAL_SERVICES: frozenset[str] = POLICY.critical_services

# Servicos nao-criticos elegiveis para perfil competitivo.
COMPETITIVE_TUNABLE_SERVICES: tuple[str, ...] = POLICY.competitive_tunable_services

# Tweaks de caminho fixo. Cada item e um `RegistryTweak` (NamedTuple), logo
# continua indexavel como a tupla de 5 do formato antigo, mas agora carrega
# tambem `provenance`, `effect`, `doc` e `note`.
REGISTRY_TWEAKS = POLICY.direct_registry_tweaks

# Tweaks expandidos por adaptador de rede com IP ativo (Nagle).
# Separados porque seu `sub_key` contem `{adapter_guid}` e nao e um
# caminho de registro real ate ser expandido.
NAGLE_TWEAKS = POLICY.per_adapter_tweaks

LOG_DIR = "logs"
LOG_FILE = "zerphyx.log"
LOG_FORMAT = "%(asctime)s | %(levelname)-8s | %(name)s | %(message)s"
LOG_DATE_FORMAT = "%Y-%m-%d %H:%M:%S"


def get_app_data_dir() -> Path:
    """Retorna a pasta base de dados da aplicacao.

    No Windows: %APPDATA%/Zerphyx. Em outros sistemas (ou quando APPDATA
    nao esta definido): ~/.zerphyx.
    """
    appdata = os.environ.get("APPDATA")
    if appdata:
        base = Path(appdata) / APP_NAME
    else:
        base = Path.home() / f".{APP_NAME.lower()}"
    base.mkdir(parents=True, exist_ok=True)
    return base


def get_state_dir() -> Path:
    path = get_app_data_dir() / "state"
    path.mkdir(parents=True, exist_ok=True)
    return path


def get_log_dir() -> Path:
    path = get_app_data_dir() / LOG_DIR
    path.mkdir(parents=True, exist_ok=True)
    return path


# `OptimizationResult` agora e uma entidade de dominio
# (`domain.entities.action_result`) e e apenas reexportada aqui.
# A direcao infrastructure -> domain e legal; a inversa nao era.
__all__ = [
    "APP_NAME",
    "APP_VERSION",
    "APP_TAGLINE",
    "POLICY",
    "GAME_PROCESSES",
    "POWER_PLAN_HIGH_PERFORMANCE",
    "CRITICAL_SERVICES",
    "COMPETITIVE_TUNABLE_SERVICES",
    "REGISTRY_TWEAKS",
    "NAGLE_TWEAKS",
    "LOG_DIR",
    "LOG_FILE",
    "LOG_FORMAT",
    "LOG_DATE_FORMAT",
    "OptimizationResult",
    "get_app_data_dir",
    "get_state_dir",
    "get_log_dir",
]
