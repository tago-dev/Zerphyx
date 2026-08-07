"""A regra de direcao de dependencia, verificada em vez de documentada.

Ate a Fase 0 a regra "Domain nao depende de Infrastructure" existia
apenas no ARCHITECTURE.md — e estava violada em 14 lugares. Este teste
existe para que ela nao possa regredir em silencio.

Na v2 em C++ este papel e cumprido pelo build graph: `zerphyx-core` e
compilado sem o SDK do Win32 no include path, entao a violacao vira erro
de compilacao. Em Python o equivalente mais proximo e analise de AST.
"""

from __future__ import annotations

import ast
import pathlib

import pytest

DOMAIN_ROOT = pathlib.Path(__file__).resolve().parents[3] / "domain"

# Pacotes que o dominio nunca pode importar.
FORBIDDEN_MODULES = frozenset(
    {
        "infrastructure",  # inverteria a direcao de dependencia
        "application",     # camada de cima
        "ui",              # camada de cima
        "psutil",          # detalhe de plataforma
        "win32api",
        "win32con",
        "win32service",
        "winreg",
        "pythoncom",
        "subprocess",      # execucao de processo e detalhe de infraestrutura
        "PyQt6",
        "tomllib",         # IO de politica pertence a infraestrutura
    }
)


def _domain_modules() -> list[pathlib.Path]:
    return sorted(DOMAIN_ROOT.rglob("*.py"))


def _imported_roots(path: pathlib.Path) -> set[str]:
    """Nomes de modulo raiz importados por um arquivo."""
    tree = ast.parse(path.read_text(encoding="utf-8"), filename=str(path))
    roots: set[str] = set()

    for node in ast.walk(tree):
        if isinstance(node, ast.Import):
            for alias in node.names:
                roots.add(alias.name.split(".")[0])
        elif isinstance(node, ast.ImportFrom):
            # `from . import x` tem level > 0 e module None: import relativo,
            # sempre dentro do proprio dominio.
            if node.level == 0 and node.module:
                roots.add(node.module.split(".")[0])

    return roots


def test_domain_has_modules_to_check():
    """Guarda contra o teste passar por nao encontrar nada."""
    assert len(_domain_modules()) > 10


@pytest.mark.parametrize(
    "module_path",
    _domain_modules(),
    ids=lambda p: str(p.relative_to(DOMAIN_ROOT)).replace("\\", "/"),
)
def test_domain_module_imports_nothing_forbidden(module_path: pathlib.Path):
    """Nenhum modulo do dominio importa infraestrutura ou plataforma.

    Cobre imports em qualquer posicao do arquivo, inclusive dentro de
    funcoes — era exatamente assim que `import psutil` estava escondido
    em `optimizer.check_and_optimize_running_game`.
    """
    violations = _imported_roots(module_path) & FORBIDDEN_MODULES

    assert not violations, (
        f"{module_path.relative_to(DOMAIN_ROOT)} importa "
        f"{sorted(violations)}, o que inverte a direcao de dependencia "
        f"definida em ARCHITECTURE.md"
    )
