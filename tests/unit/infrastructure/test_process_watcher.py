"""Testes de unidade para o WindowsProcessWatcher."""

import threading
import time
import pytest
from unittest.mock import MagicMock, patch

import pywintypes
from infrastructure.adapters.windows.process_watcher import WindowsProcessWatcher


@pytest.fixture
def mock_wmi_components():
    """Mocka componentes do pywin32 COM e WMI."""
    with (
        patch("pythoncom.CoInitialize") as mock_coinit,
        patch("pythoncom.CoUninitialize") as mock_couninit,
        patch("win32com.client.GetObject") as mock_getobj,
    ):
        mock_wmi = MagicMock()
        mock_watcher = MagicMock()
        mock_getobj.return_value = mock_wmi
        mock_wmi.ExecNotificationQuery.return_value = mock_watcher

        yield mock_watcher, mock_coinit, mock_couninit


def test_start_listening_handles_creation_event(mock_wmi_components):
    mock_watcher, _, _ = mock_wmi_components

    # Evento de criacao simulado
    mock_event = MagicMock()
    mock_event.Path_.Class = "__InstanceCreationEvent"
    mock_proc = MagicMock()
    mock_proc.Name = "cs2.exe"
    mock_proc.ProcessId = 1234
    mock_event.TargetInstance = mock_proc

    # Configura o mock_watcher para retornar o evento na primeira chamada
    # e depois parar (para evitar loop infinito no teste)
    def next_event_side_effect(*args, **kwargs):
        watcher.stop()  # Para o watcher para sair do loop
        return mock_event

    mock_watcher.NextEvent.side_effect = next_event_side_effect

    started_called = []

    def on_started(name, pid):
        started_called.append((name, pid))

    watcher = WindowsProcessWatcher(
        game_executables={"cs2.exe"},
        on_started=on_started,
    )

    watcher.start_listening()

    assert len(started_called) == 1
    assert started_called[0] == ("cs2.exe", 1234)


def test_start_listening_handles_deletion_event(mock_wmi_components):
    mock_watcher, _, _ = mock_wmi_components

    mock_event = MagicMock()
    mock_event.Path_.Class = "__InstanceDeletionEvent"
    mock_proc = MagicMock()
    mock_proc.Name = "cs2.exe"
    mock_proc.ProcessId = 1234
    mock_event.TargetInstance = mock_proc

    def next_event_side_effect(*args, **kwargs):
        watcher.stop()
        return mock_event

    mock_watcher.NextEvent.side_effect = next_event_side_effect

    stopped_called = []

    def on_stopped(name, pid):
        stopped_called.append((name, pid))

    watcher = WindowsProcessWatcher(
        game_executables={"cs2.exe"},
        on_stopped=on_stopped,
    )

    watcher.start_listening()

    assert len(stopped_called) == 1
    assert stopped_called[0] == ("cs2.exe", 1234)


def test_start_listening_ignores_untracked_games(mock_wmi_components):
    mock_watcher, _, _ = mock_wmi_components

    mock_event = MagicMock()
    mock_event.Path_.Class = "__InstanceCreationEvent"
    mock_proc = MagicMock()
    mock_proc.Name = "notepad.exe"
    mock_proc.ProcessId = 999
    mock_event.TargetInstance = mock_proc

    def next_event_side_effect(*args, **kwargs):
        watcher.stop()
        return mock_event

    mock_watcher.NextEvent.side_effect = next_event_side_effect

    started_called = []

    watcher = WindowsProcessWatcher(
        game_executables={"cs2.exe"},
        on_started=lambda n, p: started_called.append((n, p)),
    )

    watcher.start_listening()

    assert len(started_called) == 0


def test_start_listening_handles_timeout_and_continues(mock_wmi_components):
    mock_watcher, _, _ = mock_wmi_components

    # Primeiro lanca timeout de COM, depois lanca uma excessao genérica para interromper
    timeout_err = pywintypes.com_error(262148, "Timeout WBEM", None, None)
    
    calls = []
    def next_event_side_effect(*args, **kwargs):
        calls.append(1)
        if len(calls) == 1:
            raise timeout_err
        watcher.stop()
        raise Exception("Force stop loop")

    mock_watcher.NextEvent.side_effect = next_event_side_effect

    watcher = WindowsProcessWatcher(game_executables={"cs2.exe"})
    watcher.start_listening()

    # O loop deve ter rodado duas vezes (uma para o timeout e outra que parou o watcher)
    assert len(calls) == 2


def test_watcher_graceful_stop_property():
    watcher = WindowsProcessWatcher(game_executables=set())
    assert watcher.is_running is False
    watcher.stop()
    assert watcher.is_running is False
