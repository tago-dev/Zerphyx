"""Entidades de dominio."""

from .action_result import OptimizationResult
from .optimization_session import OptimizationSession
from .optimization_state import OptimizationState
from .policy_table import PolicyTable
from .registry_tweak import Effect, Provenance, RegistryTweak
from .system_snapshot import SystemSnapshot
from .game_profile import GameProfile

__all__ = [
    "OptimizationResult",
    "OptimizationSession",
    "OptimizationState",
    "PolicyTable",
    "Effect",
    "Provenance",
    "RegistryTweak",
    "SystemSnapshot",
    "GameProfile",
]
