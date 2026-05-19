"""Entidade que representa o perfil de otimização de um jogo."""

from dataclasses import dataclass, field
from typing import List


@dataclass
class GameProfile:
    """Configurações específicas de otimização para um jogo ou perfil global."""

    name: str  # "standard", "ultra", "custom"
    process_priority: bool = True
    high_resolution_timer: bool = True
    power_plan: bool = True
    disable_services: List[str] = field(default_factory=list)
    registry_tweaks: bool = False
