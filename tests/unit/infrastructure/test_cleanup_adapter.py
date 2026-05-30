"""Testes de unidade para o WindowsCleanupAdapter."""

import os
from pathlib import Path
from unittest.mock import MagicMock, patch

import pytest

from infrastructure.adapters.windows.cleanup_adapter import WindowsCleanupAdapter


@pytest.fixture
def adapter():
    return WindowsCleanupAdapter()


def test_clean_temp_files(adapter, tmp_path):
    """Verifica se a limpeza de arquivos temporários remove arquivos e pastas corretos."""
    user_temp = tmp_path / "user_temp"
    system_temp = tmp_path / "system_temp"
    user_temp.mkdir()
    system_temp.mkdir()

    # Cria alguns arquivos de teste
    file1 = user_temp / "file1.tmp"
    file1.write_text("dummy")
    sub_dir = user_temp / "subdir"
    sub_dir.mkdir()
    file2 = sub_dir / "file2.tmp"
    file2.write_text("dummy")

    file3 = system_temp / "file3.tmp"
    file3.write_text("dummy")

    # Mocks para o ambiente
    mock_env = {
        "TEMP": str(user_temp),
        "SystemRoot": str(tmp_path),
    }

    # Patch do diretório system_temp para simular C:\\Windows\\Temp
    real_system_temp = tmp_path / "Temp"
    real_system_temp.mkdir()
    file4 = real_system_temp / "file4.tmp"
    file4.write_text("dummy")

    with patch.dict(os.environ, mock_env):
        deleted, failed = adapter.clean_temp_files()

    # Deve ter deletado file1, subdir (e recursivamente file2), e file4
    assert deleted > 0
    assert failed == 0
    assert not file1.exists()
    assert not sub_dir.exists()
    assert not file4.exists()


def test_clean_prefetch(adapter, tmp_path):
    """Verifica se a limpeza da pasta Prefetch deleta todos os arquivos."""
    prefetch = tmp_path / "Prefetch"
    prefetch.mkdir()
    file1 = prefetch / "test.pf"
    file1.write_text("dummy")

    mock_env = {"SystemRoot": str(tmp_path)}

    with patch.dict(os.environ, mock_env):
        deleted, failed = adapter.clean_prefetch()

    assert deleted == 1
    assert failed == 0
    assert not file1.exists()


def test_empty_recycle_bin(adapter):
    """Verifica se a chamada nativa de esvaziar lixeira interage corretamente com ctypes."""
    with patch("ctypes.windll.shell32.SHEmptyRecycleBinW") as mock_empty:
        mock_empty.return_value = 0 # Sucesso
        success = adapter.empty_recycle_bin()
        assert success is True
        mock_empty.assert_called_once_with(None, None, 7)

        # Simula falha
        mock_empty.reset_mock()
        mock_empty.return_value = -1 # Código de erro
        success = adapter.empty_recycle_bin()
        assert success is False


def test_clean_windows_update_cache(adapter, tmp_path):
    """Verifica se a limpeza do SoftwareDistribution remove arquivos."""
    update_dir = tmp_path / "SoftwareDistribution" / "Download"
    update_dir.mkdir(parents=True)
    file1 = update_dir / "update.cab"
    file1.write_text("dummy")

    mock_env = {"SystemRoot": str(tmp_path)}

    with patch.dict(os.environ, mock_env):
        deleted, failed = adapter.clean_windows_update_cache()

    assert deleted == 1
    assert failed == 0
    assert not file1.exists()


def test_clean_thumbnail_cache(adapter, tmp_path):
    """Verifica se deleta thumbcache_*.db no local appdata."""
    explorer_dir = tmp_path / "Microsoft" / "Windows" / "Explorer"
    explorer_dir.mkdir(parents=True)
    file1 = explorer_dir / "thumbcache_128.db"
    file1.write_text("dummy")
    file2 = explorer_dir / "other_file.txt"
    file2.write_text("dummy")

    mock_env = {"LOCALAPPDATA": str(tmp_path)}

    with patch.dict(os.environ, mock_env):
        deleted, failed = adapter.clean_thumbnail_cache()

    assert deleted == 1
    assert failed == 0
    assert not file1.exists()
    assert file2.exists() # Não deve deletar arquivos que não batam com o padrão
