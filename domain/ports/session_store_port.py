"""Porta de dominio para persistencia de sessoes de otimizacao.

O dominio decide *quando* uma sessao precisa ser durável; nao sabe se
isso vira JSON, journal binario ou banco. Na v2 este contrato se torna
`zerphyx::core::ports::IJournal` e ganha semantica write-ahead
(`begin` / `append` / `mark` / `commit`), mas na Fase 0 espelhamos
exatamente o `SessionStore` existente para nao mudar comportamento.

Ver MIGRATION.md — paridade comportamental e o criterio de aceite.
"""

from typing import Any, Protocol


class SessionStorePort(Protocol):
    """Contrato de persistencia de sessao consumido pelo dominio."""

    def save(self, session_data: dict[str, Any]) -> Any:
        ...

    def update_status(self, session_id: str, status: str) -> None:
        ...

    def update_snapshot(self, session_id: str, snapshot: dict[str, Any]) -> None:
        ...

    def load(self, session_id: str) -> dict[str, Any] | None:
        ...

    def load_latest_active(self) -> dict[str, Any] | None:
        ...


class InMemorySessionStore:
    """Store volatil, usado como default em testes.

    Deliberadamente NAO durável: se o processo morre, o estado some. Esse
    e exatamente o defeito #2 que o journal da v2 corrige — aqui ele so
    existe para permitir construir o dominio sem tocar em disco.
    """

    def __init__(self) -> None:
        self._sessions: dict[str, dict[str, Any]] = {}

    def save(self, session_data: dict[str, Any]) -> dict[str, Any]:
        self._sessions[session_data["id"]] = dict(session_data)
        return session_data

    def update_status(self, session_id: str, status: str) -> None:
        session = self._sessions.get(session_id)
        if session is not None:
            session["status"] = status

    def update_snapshot(self, session_id: str, snapshot: dict[str, Any]) -> None:
        session = self._sessions.get(session_id)
        if session is not None:
            session["snapshot"] = snapshot

    def load(self, session_id: str) -> dict[str, Any] | None:
        return self._sessions.get(session_id)

    def load_latest_active(self) -> dict[str, Any] | None:
        for session in reversed(list(self._sessions.values())):
            if session.get("status") == "active":
                return session
        return None
