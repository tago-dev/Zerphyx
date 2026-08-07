"""Resultado estruturado de uma operacao de dominio.

Esta entidade vive no dominio de proposito. Ela cruza todas as portas e
e o valor de retorno de praticamente toda operacao do sistema — se
morasse em `infrastructure`, todo port do dominio dependeria da infra
(era o caso ate a Fase 0 da migracao).

Na v2 em C++ este tipo vira `zerphyx::core::domain::ActionResult`.
"""

from dataclasses import dataclass
from typing import Any


@dataclass
class OptimizationResult:
    """Resultado estruturado de cada operacao."""

    success: bool
    action: str
    message: str
    original_value: Any = None
    new_value: Any = None

    def __str__(self) -> str:
        status = "OK" if self.success else "FAIL"
        return f"[{status}] {self.action}: {self.message}"
