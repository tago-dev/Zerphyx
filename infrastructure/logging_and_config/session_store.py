"""Persistencia de sessoes de otimizacao no disco."""

import json
from hashlib import sha256
from pathlib import Path
from typing import Any

from infrastructure.logging_and_config.settings import get_state_dir


INTEGRITY_FIELD = "integrity_hash"


def compute_session_hash(session_data: dict[str, Any]) -> str:
    """Calcula SHA-256 determinista sobre o conteudo da sessao.

    O campo `integrity_hash` eh excluido do calculo para permitir
    verificacao idempotente. A serializacao usa `sort_keys` e
    `separators` compactos para garantir estabilidade byte a byte.
    """
    payload = {k: v for k, v in session_data.items() if k != INTEGRITY_FIELD}
    serialized = json.dumps(
        payload,
        sort_keys=True,
        separators=(",", ":"),
        default=str,
        ensure_ascii=False,
    )
    return sha256(serialized.encode("utf-8")).hexdigest()


def verify_session_integrity(session_data: dict[str, Any]) -> bool:
    """Retorna True se o hash armazenado bate com o conteudo atual."""
    stored = session_data.get(INTEGRITY_FIELD)
    if not stored:
        return False
    return stored == compute_session_hash(session_data)


class SessionStore:
    """Gerencia leitura/escrita de sessoes em %APPDATA%/Zerphyx/state/."""

    def __init__(self, state_dir: str | Path | None = None) -> None:
        self._state_dir = Path(state_dir) if state_dir is not None else get_state_dir()
        self._state_dir.mkdir(parents=True, exist_ok=True)

    def save(self, session_data: dict[str, Any]) -> Path:
        session_id = session_data["id"]
        session_data[INTEGRITY_FIELD] = compute_session_hash(session_data)
        path = self._state_dir / f"session_{session_id}.json"
        path.write_text(json.dumps(session_data, indent=2), encoding="utf-8")
        return path

    def update_status(self, session_id: str, status: str) -> None:
        session = self.load(session_id)
        if not session:
            return
        session["status"] = status
        self.save(session)

    def update_snapshot(self, session_id: str, snapshot: dict[str, Any]) -> None:
        session = self.load(session_id)
        if not session:
            return
        session["snapshot"] = snapshot
        self.save(session)

    def load(self, session_id: str) -> dict[str, Any] | None:
        path = self._state_dir / f"session_{session_id}.json"
        if not path.exists():
            return None
        return json.loads(path.read_text(encoding="utf-8"))

    def verify(self, session_id: str) -> bool:
        """Verifica integridade do arquivo persistido."""
        session = self.load(session_id)
        if session is None:
            return False
        return verify_session_integrity(session)

    def load_all(self) -> list[dict[str, Any]]:
        files = sorted(
            self._state_dir.glob("session_*.json"),
            key=lambda p: p.stat().st_mtime,
            reverse=True,
        )
        sessions: list[dict[str, Any]] = []
        for file_path in files:
            try:
                sessions.append(json.loads(file_path.read_text(encoding="utf-8")))
            except Exception:
                continue
        return sessions

    def load_latest_active(self) -> dict[str, Any] | None:
        candidates = sorted(
            self._state_dir.glob("session_*.json"),
            key=lambda p: p.stat().st_mtime,
            reverse=True,
        )
        for file_path in candidates:
            session = json.loads(file_path.read_text(encoding="utf-8"))
            if session.get("status") == "active":
                return session
        return None
