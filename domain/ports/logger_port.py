"""Porta de dominio para logging estruturado.

O dominio nao conhece `logging`, arquivos ou Event Log — apenas este
contrato. A implementacao concreta vive em
`infrastructure.logging_and_config.logger`.

Na v2 em C++ isto vira `zerphyx::core::ports::ILogSink`.
"""

from typing import Protocol


class LoggerPort(Protocol):
    """Contrato de logging consumido pelo dominio."""

    def debug(self, message: str) -> None:
        ...

    def info(self, message: str) -> None:
        ...

    def warning(self, message: str) -> None:
        ...

    def error(self, message: str) -> None:
        ...

    def log_modification(
        self, action: str, original_value: str, new_value: str
    ) -> None:
        ...

    def log_restoration(self, action: str, restored_value: str) -> None:
        ...


class NullLogger:
    """Implementacao inerte, usada como default em testes.

    Existe para que o dominio possa ser construido sem nenhuma dependencia
    de infraestrutura. O wiring de producao (`OptimizationController`)
    injeta o logger real — nunca confie neste default fora de teste.
    """

    def debug(self, message: str) -> None:
        return None

    def info(self, message: str) -> None:
        return None

    def warning(self, message: str) -> None:
        return None

    def error(self, message: str) -> None:
        return None

    def log_modification(
        self, action: str, original_value: str, new_value: str
    ) -> None:
        return None

    def log_restoration(self, action: str, restored_value: str) -> None:
        return None
