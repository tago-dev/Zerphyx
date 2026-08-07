"""Adapter Windows para deteccao e prioridade de processos."""

from typing import Optional

import psutil

from infrastructure.logging_and_config import get_logger
from infrastructure.logging_and_config.settings import GAME_PROCESSES, OptimizationResult


class ProcessAdapter:
    """Operacoes de processo em nivel de sistema operacional."""

    def __init__(self) -> None:
        self._logger = get_logger()
        self._original_priorities: dict[int, int] = {}

    @property
    def original_priorities(self) -> dict[int, int]:
        return self._original_priorities.copy()

    def find_game_process(self) -> Optional[psutil.Process]:
        game_executables = set(GAME_PROCESSES.values())

        for proc in psutil.process_iter(["pid", "name"]):
            try:
                if proc.info["name"] in game_executables:
                    self._logger.info(
                        f"Found game process: {proc.info['name']} "
                        f"(PID: {proc.info['pid']})"
                    )
                    return proc
            except (psutil.NoSuchProcess, psutil.AccessDenied):
                continue
        return None

    def get_game_name(self, process_name: str) -> str:
        for game, exe in GAME_PROCESSES.items():
            if exe.lower() == process_name.lower():
                return game
        return process_name

    def set_high_priority(self, pid: int) -> OptimizationResult:
        try:
            proc = psutil.Process(pid)
            original_nice = proc.nice()

            if original_nice == psutil.HIGH_PRIORITY_CLASS:
                return OptimizationResult(
                    success=True,
                    action="process_priority",
                    message=f"Process PID {pid} is already at HIGH priority",
                    original_value=original_nice,
                    new_value=original_nice,
                )

            self._original_priorities[pid] = original_nice
            proc.nice(psutil.HIGH_PRIORITY_CLASS)

            name = proc.name()
            self._logger.log_modification(
                f"Process Priority ({name}, PID: {pid})",
                str(original_nice),
                str(psutil.HIGH_PRIORITY_CLASS),
            )

            return OptimizationResult(
                success=True,
                action="process_priority",
                message=f"Set {name} (PID: {pid}) to HIGH priority",
                original_value=original_nice,
                new_value=psutil.HIGH_PRIORITY_CLASS,
            )
        except psutil.NoSuchProcess:
            return OptimizationResult(
                success=False,
                action="process_priority",
                message=f"Process PID {pid} no longer exists",
            )
        except psutil.AccessDenied:
            return OptimizationResult(
                success=False,
                action="process_priority",
                message=(
                    f"Access denied setting priority for PID {pid}. "
                    "Ensure administrator privileges."
                ),
            )
        except Exception as exc:
            self._logger.error(f"Failed to set priority for PID {pid}: {exc}")
            return OptimizationResult(
                success=False,
                action="process_priority",
                message=f"Failed to set priority: {exc}",
            )

    def restore_priority(self, pid: int) -> OptimizationResult:
        if pid not in self._original_priorities:
            return OptimizationResult(
                success=True,
                action="priority_restore",
                message=f"No stored priority for PID {pid}. Nothing to restore.",
            )

        original = self._original_priorities[pid]
        try:
            proc = psutil.Process(pid)
            proc.nice(original)

            name = proc.name()
            self._logger.log_restoration(
                f"Process Priority ({name}, PID: {pid})",
                str(original),
            )
            del self._original_priorities[pid]

            return OptimizationResult(
                success=True,
                action="priority_restore",
                message=f"Restored {name} (PID: {pid}) to original priority",
                original_value=psutil.HIGH_PRIORITY_CLASS,
                new_value=original,
            )
        except psutil.NoSuchProcess:
            del self._original_priorities[pid]
            return OptimizationResult(
                success=True,
                action="priority_restore",
                message=f"Process PID {pid} already closed - no restore needed",
            )
        except psutil.AccessDenied:
            return OptimizationResult(
                success=False,
                action="priority_restore",
                message=f"Access denied restoring priority for PID {pid}",
            )
        except Exception as exc:
            self._logger.error(f"Unexpected restore error for PID {pid}: {exc}")
            return OptimizationResult(
                success=False,
                action="priority_restore",
                message=f"Failed to restore priority for PID {pid}: {exc}",
            )

    def restore_all_priorities(self) -> list[OptimizationResult]:
        results: list[OptimizationResult] = []
        pids = list(self._original_priorities.keys())
        for pid in pids:
            results.append(self.restore_priority(pid))
        return results

    def restore_snapshot(self, priorities: dict[int, int]) -> list[OptimizationResult]:
        """Restaura prioridades a partir de snapshot persistido."""
        self._original_priorities.update(priorities)
        return self.restore_all_priorities()

    def snapshot_priorities(self) -> dict[int, int]:
        """Coleta prioridades atuais dos processos de jogo conhecidos.

        Deve ser chamado antes de qualquer mutacao para registrar o estado
        pre-otimizacao no snapshot da sessao.
        """
        game_executables = set(GAME_PROCESSES.values())
        priorities: dict[int, int] = {}
        for proc in psutil.process_iter(["pid", "name"]):
            try:
                if proc.info["name"] in game_executables:
                    priorities[proc.info["pid"]] = proc.nice()
            except (psutil.NoSuchProcess, psutil.AccessDenied):
                continue
        return priorities

    def is_process_alive(self, pid: int) -> bool:
        """True se o PID ainda corresponde a um processo em execucao.

        Implementa `ProcessPort.is_process_alive`. Existe para que o
        dominio possa checar liveness sem importar psutil.
        """
        try:
            return psutil.pid_exists(pid)
        except Exception:
            return False
