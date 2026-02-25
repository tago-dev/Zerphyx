"""Entidade para snapshot do estado do sistema."""

from dataclasses import dataclass
from typing import Dict, Optional


@dataclass
class SystemSnapshot:
    """Representa estado observavel para restauracao e auditoria."""

    active_power_plan: Optional[str] = None
    process_priorities: Dict[int, int] | None = None
