"""Entidades de estado da otimizacao."""

from dataclasses import dataclass, field
from typing import List, Optional

from infrastructure.logging_and_config.settings import OptimizationResult


@dataclass
class OptimizationState:
    """Snapshot do estado alterado pela otimizacao."""

    is_competitive_mode: bool = False
    original_power_plan: Optional[str] = None
    optimized_process_pid: Optional[int] = None
    modifications: List[OptimizationResult] = field(default_factory=list)
    active_profile: str = "standard"
