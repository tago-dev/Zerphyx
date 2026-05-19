"""Entidade de sessao transacional de otimizacao."""

from dataclasses import dataclass, field
from datetime import datetime, timezone
from typing import Any


@dataclass
class OptimizationSession:
    """Representa uma sessao de otimizacao persistida em disco."""

    id: str
    status: str
    started_at: str = field(default_factory=lambda: datetime.now(timezone.utc).isoformat())
    applied_actions: list[str] = field(default_factory=list)
    snapshot_reference: str | None = None
    integrity_hash: str | None = None
    snapshot: dict[str, Any] = field(default_factory=dict)
