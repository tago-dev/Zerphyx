"""Adapter Windows para limpeza e otimização de arquivos de sistema."""

import ctypes
import os
import shutil
from pathlib import Path
from typing import Tuple

from infrastructure.logging_and_config import get_logger


class WindowsCleanupAdapter:
    """Implementa rotinas robustas de limpeza de arquivos temporários e caches no Windows."""

    def __init__(self) -> None:
        self._logger = get_logger()

    def clean_temp_files(self) -> Tuple[int, int]:
        """Limpa arquivos temporários do usuário (%TEMP%) e do sistema (C:\\Windows\\Temp).
        
        Retorna uma tupla (sucessos, falhas) representando o número de arquivos deletados.
        """
        deleted = 0
        failed = 0
        temp_paths = []

        # Temp do Usuário (%TEMP%)
        user_temp = os.environ.get("TEMP")
        if user_temp:
            temp_paths.append(Path(user_temp))

        # Temp do Sistema (C:\\Windows\\Temp)
        system_root = os.environ.get("SystemRoot", "C:\\Windows")
        system_temp = Path(system_root) / "Temp"
        if system_temp.exists():
            temp_paths.append(system_temp)

        for base_path in temp_paths:
            try:
                for item in base_path.glob("*"):
                    try:
                        if item.is_file() or item.is_symlink():
                            item.unlink()
                        elif item.is_dir():
                            shutil.rmtree(item)
                        deleted += 1
                    except Exception:
                        failed += 1
            except Exception as exc:
                self._logger.debug(f"Falha ao ler diretório de temp {base_path}: {exc}")

        self._logger.info(f"Limpeza de arquivos temporários concluída: {deleted} removidos, {failed} falhas")
        return deleted, failed

    def clean_prefetch(self) -> Tuple[int, int]:
        """Limpa a pasta C:\\Windows\\Prefetch.
        
        Retorna uma tupla (sucessos, falhas).
        """
        deleted = 0
        failed = 0
        system_root = os.environ.get("SystemRoot", "C:\\Windows")
        prefetch_path = Path(system_root) / "Prefetch"
        
        if not prefetch_path.exists():
            self._logger.warning("Pasta Prefetch não localizada")
            return 0, 0

        try:
            for item in prefetch_path.glob("*"):
                try:
                    if item.is_file() or item.is_symlink():
                        item.unlink()
                    elif item.is_dir():
                        shutil.rmtree(item)
                    deleted += 1
                except Exception:
                    failed += 1
        except Exception as exc:
            self._logger.error(f"Falha ao acessar a pasta Prefetch: {exc}")
            return 0, 0

        self._logger.info(f"Limpeza da pasta Prefetch concluída: {deleted} removidos, {failed} falhas")
        return deleted, failed

    def empty_recycle_bin(self) -> bool:
        """Esvazia a lixeira de todas as unidades de disco silenciosamente via Shell API do Windows.
        
        Retorna True se executado com sucesso.
        """
        try:
            # Constantes da Shell API:
            # 7 = SHERB_NOCONFIRMATION (sem popup) | SHERB_NOPROGRESSUI (sem barra de progresso) | SHERB_NOSOUND (sem som)
            result = ctypes.windll.shell32.SHEmptyRecycleBinW(None, None, 7)
            success = (result == 0)
            if success:
                self._logger.info("Lixeira esvaziada com sucesso")
            else:
                self._logger.warning(f"SHEmptyRecycleBinW retornou código {result}")
            return success
        except Exception as exc:
            self._logger.error(f"Falha ao esvaziar a lixeira: {exc}")
            return False

    def clean_windows_update_cache(self) -> Tuple[int, int]:
        """Limpa o cache de downloads do Windows Update (SoftwareDistribution\\Download).
        
        Retorna uma tupla (sucessos, falhas).
        """
        deleted = 0
        failed = 0
        system_root = os.environ.get("SystemRoot", "C:\\Windows")
        update_path = Path(system_root) / "SoftwareDistribution" / "Download"
        
        if not update_path.exists():
            self._logger.info("Pasta de downloads do Windows Update não localizada")
            return 0, 0

        try:
            for item in update_path.glob("*"):
                try:
                    if item.is_file() or item.is_symlink():
                        item.unlink()
                    elif item.is_dir():
                        shutil.rmtree(item)
                    deleted += 1
                except Exception:
                    failed += 1
        except Exception as exc:
            self._logger.error(f"Falha ao acessar pasta do Windows Update: {exc}")
            return 0, 0

        self._logger.info(f"Limpeza de cache do Windows Update concluída: {deleted} removidos, {failed} falhas")
        return deleted, failed

    def clean_thumbnail_cache(self) -> Tuple[int, int]:
        """Limpa os arquivos de banco de dados de cache de miniaturas (*.db) na pasta do Explorer.
        
        Retorna uma tupla (sucessos, falhas).
        """
        deleted = 0
        failed = 0
        local_appdata = os.environ.get("LOCALAPPDATA")
        if not local_appdata:
            return 0, 0
        
        explorer_path = Path(local_appdata) / "Microsoft" / "Windows" / "Explorer"
        if not explorer_path.exists():
            return 0, 0

        try:
            for item in explorer_path.glob("thumbcache_*.db"):
                try:
                    item.unlink()
                    deleted += 1
                except Exception:
                    failed += 1
        except Exception as exc:
            self._logger.error(f"Falha ao acessar a pasta do cache de miniaturas: {exc}")
            return 0, 0

        self._logger.info(f"Limpeza de cache de miniaturas concluída: {deleted} removidos, {failed} falhas")
        return deleted, failed
