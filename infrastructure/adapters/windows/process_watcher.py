"""Adapter Windows para monitoramento de processos baseado em eventos do kernel (WMI)."""

import time
from typing import Callable, Optional, Set

import pythoncom
import pywintypes
import win32com.client

from infrastructure.logging_and_config import get_logger


class WindowsProcessWatcher:
    """Escuta eventos do Windows (WMI) para criacao/destruicao de processos de jogos."""

    def __init__(
        self,
        game_executables: Set[str],
        on_started: Optional[Callable[[str, int], None]] = None,
        on_stopped: Optional[Callable[[str, int], None]] = None,
        on_error: Optional[Callable[[Exception], None]] = None,
    ) -> None:
        self._logger = get_logger()
        self._game_executables = {exe.lower() for exe in game_executables}
        self._on_started = on_started
        self._on_stopped = on_stopped
        self._on_error = on_error
        self._running = False

    @property
    def is_running(self) -> bool:
        return self._running

    def start_listening(self) -> None:
        """Loop bloqueante de escuta de eventos WMI. Deve ser executado em thread separada."""
        self._running = True
        self._logger.info("Starting WMI Process Watcher")

        # Inicializa o subsistema COM para esta thread
        pythoncom.CoInitialize()
        try:
            # Conecta ao servico WMI local
            wmi = win32com.client.GetObject("winmgmts:")
            
            # Executa uma busca de notificacao de eventos de criacao e encerramento de processos.
            # WITHIN 1 especifica um intervalo de polling interno do WMI de 1 segundo.
            query = (
                "SELECT * FROM __InstanceOperationEvent WITHIN 1 "
                "WHERE TargetInstance ISA 'Win32_Process' "
                "AND (__Class = '__InstanceCreationEvent' OR __Class = '__InstanceDeletionEvent')"
            )
            watcher = wmi.ExecNotificationQuery(query)

            self._logger.info("WMI Process Watcher registered query successfully")

            while self._running:
                try:
                    # NextEvent(1000) espera ate 1000ms (1s) por um evento antes de estourar timeout.
                    # Isso nos permite verificar o flag self._running e encerrar a thread de forma limpa.
                    event = watcher.NextEvent(1000)
                    process = event.TargetInstance
                    name = getattr(process, "Name", None)
                    pid = getattr(process, "ProcessId", None)

                    if not name or pid is None:
                        continue

                    if name.lower() in self._game_executables:
                        event_class = event.Path_.Class
                        if event_class == "__InstanceCreationEvent":
                            self._logger.info(f"[WMI Event] Game started: {name} (PID: {pid})")
                            if self._on_started:
                                self._on_started(name, pid)
                        elif event_class == "__InstanceDeletionEvent":
                            self._logger.info(f"[WMI Event] Game stopped: {name} (PID: {pid})")
                            if self._on_stopped:
                                self._on_stopped(name, pid)

                except pywintypes.com_error as err:
                    # WBEM_S_TIMEDOUT (0x00040004 ou HRESULT correspondente) eh normal
                    # quando nenhum processo eh criado/fechado durante o timeout de 1s.
                    # Simplesmente ignoramos e continuamos a escuta.
                    hresult = err.hresult
                    # Tratamos hresult positivo/negativo ou com formato decimal do pywin32
                    if hresult in (0x40004, 262148, -2147217357):
                        continue
                    # Se for outro erro com, logamos mas nao encerramos a thread a menos que seja critico
                    self._logger.debug(f"WMI NextEvent check com_error: {err}")
                    time.sleep(0.5)
                except Exception as exc:
                    self._logger.error(f"Unexpected error in WMI loop: {exc}")
                    time.sleep(1.0)

        except Exception as exc:
            self._logger.error(f"Failed to start WMI Process Watcher: {exc}")
            if self._on_error:
                self._on_error(exc)
            self._running = False
        finally:
            pythoncom.CoUninitialize()
            self._logger.info("WMI Process Watcher stopped")

    def stop(self) -> None:
        """Sinaliza para o loop encerrar na proxima iteracao."""
        self._running = False
