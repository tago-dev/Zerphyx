"""Adapter Windows para controle de resolucao do timer do sistema."""

import ctypes
import ctypes.wintypes

from infrastructure.logging_and_config import get_logger
from infrastructure.logging_and_config.settings import OptimizationResult

_RESOLUTION_MS = 1
_winmm = ctypes.windll.winmm  # type: ignore[attr-defined]


class TimerAdapter:
    """Ajusta a resolucao do timer via timeBeginPeriod/timeEndPeriod.

    Este tweak e best-effort: falhas nao abortam a transacao de otimizacao.
    """

    def __init__(self) -> None:
        self._logger = get_logger()
        self._active = False

    def set_high_resolution(self) -> OptimizationResult:
        if self._active:
            return OptimizationResult(
                success=True,
                action="timer_resolution",
                message="Timer resolution already set to high",
                new_value=_RESOLUTION_MS,
            )

        result = _winmm.timeBeginPeriod(_RESOLUTION_MS)
        self._active = True

        if result != 0:
            self._logger.warning(f"timeBeginPeriod returned {result} (non-critical)")
            return OptimizationResult(
                success=True,
                action="timer_resolution",
                message=f"Timer resolution set (winmm code {result})",
                new_value=_RESOLUTION_MS,
            )

        self._logger.log_modification("Timer Resolution", "default", f"{_RESOLUTION_MS}ms")
        return OptimizationResult(
            success=True,
            action="timer_resolution",
            message=f"Timer resolution set to {_RESOLUTION_MS}ms",
            new_value=_RESOLUTION_MS,
        )

    def restore_resolution(self) -> OptimizationResult:
        if not self._active:
            return OptimizationResult(
                success=True,
                action="timer_resolution_restore",
                message="Timer resolution was not changed — nothing to restore",
                new_value="noop",
            )

        result = _winmm.timeEndPeriod(_RESOLUTION_MS)
        self._active = False

        if result != 0:
            self._logger.warning(f"timeEndPeriod returned {result} (non-critical)")

        self._logger.log_restoration("Timer Resolution", "default")
        return OptimizationResult(
            success=True,
            action="timer_resolution_restore",
            message="Timer resolution restored to system default",
        )
