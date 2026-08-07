"""Entidade que descreve um tweak de registro, sua procedencia e seu efeito.

`RegistryTweak` e um NamedTuple, nao uma dataclass, por dois motivos:

1. Os cinco primeiros campos mantem a ordem posicional do formato antigo
   (tupla de 5), entao `tweak[0]`/`tweak[1]`/`tweak[2]` continuam validos
   e `SafetyValidator` aceita tanto tuplas cruas quanto esta entidade.
2. Ele carrega `provenance` e `effect`, tornando verificaveis em codigo
   duas regras que antes dependiam de revisao manual: "todo tweak cita
   documentacao da Microsoft" e "todo tweak realmente faz alguma coisa".

Ver ARCHITECTURE.md → Safety Model → Tweak provenance
e docs/POLICY_AUDIT.md para o resultado da auditoria da Fase 0.
"""

from enum import Enum
from typing import NamedTuple


class Provenance(str, Enum):
    """Nivel de documentacao oficial de um tweak."""

    DOCUMENTED = "documented"
    """Documentado pela Microsoft para Windows 10/11."""

    LEGACY_DOCUMENTED = "legacy-documented"
    """Documentado pela Microsoft, mas em material de versao anterior.
    A chave continua honrada pelo SO; a referencia esta em docs legadas."""

    UNDOCUMENTED = "undocumented"
    """Sem documentacao oficial. Viola o principio declarado do projeto
    ("no undocumented tweaks") e exige decisao explicita antes do port."""


class Effect(str, Enum):
    """O que o tweak realmente faz no sistema."""

    ACTIVE = "active"
    """Muda comportamento do SO imediatamente."""

    NO_OP = "no-op"
    """Verificado sem efeito: a Microsoft documenta que o valor e
    ignorado, sobrescrito ou fixado em outro valor."""

    REQUIRES_REBOOT = "requires-reboot"
    """So passa a valer — e so e revertido — apos reiniciar o sistema."""


class RegistryTweak(NamedTuple):
    """Um tweak de registro reversivel, com procedencia rastreavel."""

    hive: str
    sub_key: str
    value_name: str
    value: int | str
    value_type: str
    provenance: Provenance = Provenance.UNDOCUMENTED
    effect: Effect = Effect.ACTIVE
    doc: str = ""
    note: str = ""
    per_adapter: bool = False
    """True quando `sub_key` contem `{adapter_guid}` e o tweak precisa ser
    expandido por adaptador de rede com IP ativo. Estes NAO entram em
    `REGISTRY_TWEAKS` — sao aplicados por um caminho dedicado."""

    @property
    def is_documented(self) -> bool:
        return self.provenance is not Provenance.UNDOCUMENTED

    @property
    def is_effective(self) -> bool:
        return self.effect is not Effect.NO_OP
