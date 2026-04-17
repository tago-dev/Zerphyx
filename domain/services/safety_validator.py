"""SafetyValidator: enforca regras hardcoded do modelo de seguranca.

O validador roda antes de qualquer mutacao e rejeita configuracoes que
tentem tocar em servicos criticos, componentes de anti-cheat, Windows
Defender ou configuracoes de boot (BCD). Falha fechada: qualquer
violacao aborta a otimizacao.
"""

from __future__ import annotations

from typing import Iterable

from infrastructure.logging_and_config.settings import (
    COMPETITIVE_TUNABLE_SERVICES,
    CRITICAL_SERVICES,
    REGISTRY_TWEAKS,
    OptimizationResult,
)


FORBIDDEN_REGISTRY_FRAGMENTS: tuple[str, ...] = (
    r"BCD",
    r"Windows Defender",
    r"WinDefend",
    r"SecurityHealthService",
    r"EasyAntiCheat",
    r"BEService",
    r"BattlEye",
    r"SecureBoot",
    r"\Boot\\",
)


class SafetyValidator:
    """Valida estaticamente o conjunto de mutacoes planejadas.

    As regras sao deterministas e nao dependem de IO. Recebe os conjuntos
    por injecao para facilitar teste e extensao (plugins).
    """

    def __init__(
        self,
        *,
        critical_services: Iterable[str] = CRITICAL_SERVICES,
        competitive_services: Iterable[str] = COMPETITIVE_TUNABLE_SERVICES,
        registry_tweaks: Iterable[tuple] = REGISTRY_TWEAKS,
        forbidden_registry_fragments: Iterable[str] = FORBIDDEN_REGISTRY_FRAGMENTS,
    ) -> None:
        self._critical_services = frozenset(s.lower() for s in critical_services)
        self._competitive_services = tuple(competitive_services)
        self._registry_tweaks = tuple(registry_tweaks)
        self._forbidden_fragments = tuple(
            f.lower() for f in forbidden_registry_fragments
        )

    def validate(self) -> OptimizationResult:
        violations: list[str] = []

        violations.extend(self._check_services())
        violations.extend(self._check_registry())

        if violations:
            return OptimizationResult(
                success=False,
                action="safety_check",
                message="Safety violations: " + "; ".join(violations),
            )

        return OptimizationResult(
            success=True,
            action="safety_check",
            message="Safety validation passed",
        )

    def _check_services(self) -> list[str]:
        violations: list[str] = []
        for svc in self._competitive_services:
            if svc.lower() in self._critical_services:
                violations.append(
                    f"service '{svc}' is marked critical and cannot be tuned"
                )
        return violations

    def _check_registry(self) -> list[str]:
        violations: list[str] = []
        for tweak in self._registry_tweaks:
            if len(tweak) < 3:
                violations.append(f"malformed registry tweak: {tweak!r}")
                continue
            _, sub_key, value_name = tweak[0], tweak[1], tweak[2]
            target = f"{sub_key}\\{value_name}".lower()
            for fragment in self._forbidden_fragments:
                if fragment in target:
                    violations.append(
                        f"registry tweak '{sub_key}\\{value_name}' "
                        f"matches forbidden fragment '{fragment}'"
                    )
                    break
        return violations
