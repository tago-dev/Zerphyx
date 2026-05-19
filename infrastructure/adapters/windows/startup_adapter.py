"""Adapter Windows para automação de inicialização automática."""

import sys
from pathlib import Path
from infrastructure.logging_and_config import get_logger
from infrastructure.logging_and_config.settings import OptimizationResult

try:
    import winreg
except ImportError:
    winreg = None  # type: ignore[assignment]


class StartupAdapter:
    """Gerencia a chave de registro do Windows para inicialização automática (Run key)."""

    REG_PATH = r"Software\Microsoft\Windows\CurrentVersion\Run"
    KEY_NAME = "Zerphyx"

    def __init__(self) -> None:
        self._logger = get_logger()

    def _get_launch_command(self) -> str:
        """Determina o comando correto para lançar a aplicação (script python ou executável empacotado)."""
        frozen = getattr(sys, "frozen", False)
        if frozen:
            return f'"{sys.executable}" --minimized'
        
        # Modo de desenvolvimento
        main_script = Path(sys.argv[0]).resolve()
        return f'"{sys.executable}" "{main_script}" --minimized'

    def is_enabled(self) -> bool:
        """Retorna True se a chave Zerphyx existe e aponta para o comando atual."""
        if winreg is None:
            self._logger.warning("winreg not available (non-Windows system)")
            return False

        try:
            with winreg.OpenKey(winreg.HKEY_CURRENT_USER, self.REG_PATH, 0, winreg.KEY_READ) as key:
                try:
                    val, _ = winreg.QueryValueEx(key, self.KEY_NAME)
                    return bool(val)
                except FileNotFoundError:
                    return False
        except Exception as exc:
            self._logger.error(f"Error reading startup registry key: {exc}")
            return False

    def enable(self) -> OptimizationResult:
        """Adiciona a entrada no registro HKCU Run."""
        if winreg is None:
            return OptimizationResult(
                success=False,
                action="startup_enable",
                message="winreg not available (non-Windows system)",
            )

        cmd = self._get_launch_command()
        try:
            with winreg.OpenKey(winreg.HKEY_CURRENT_USER, self.REG_PATH, 0, winreg.KEY_SET_VALUE) as key:
                winreg.SetValueEx(key, self.KEY_NAME, 0, winreg.REG_SZ, cmd)
            self._logger.info(f"Startup autostart enabled: {cmd}")
            return OptimizationResult(
                success=True,
                action="startup_enable",
                message="Startup automation enabled successfully",
                new_value=cmd,
            )
        except Exception as exc:
            self._logger.error(f"Failed to enable startup automation: {exc}")
            return OptimizationResult(
                success=False,
                action="startup_enable",
                message=f"Failed to enable startup automation: {exc}",
            )

    def disable(self) -> OptimizationResult:
        """Remove a entrada no registro HKCU Run."""
        if winreg is None:
            return OptimizationResult(
                success=False,
                action="startup_disable",
                message="winreg not available (non-Windows system)",
            )

        try:
            with winreg.OpenKey(winreg.HKEY_CURRENT_USER, self.REG_PATH, 0, winreg.KEY_SET_VALUE) as key:
                try:
                    winreg.DeleteValue(key, self.KEY_NAME)
                    self._logger.info("Startup autostart disabled")
                except FileNotFoundError:
                    # Se já não existia, consideramos sucesso
                    pass
            return OptimizationResult(
                success=True,
                action="startup_disable",
                message="Startup automation disabled successfully",
            )
        except Exception as exc:
            self._logger.error(f"Failed to disable startup automation: {exc}")
            return OptimizationResult(
                success=False,
                action="startup_disable",
                message=f"Failed to disable startup automation: {exc}",
            )
