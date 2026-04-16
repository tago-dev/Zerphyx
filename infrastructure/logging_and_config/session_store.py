"""Persistencia de sessoes de otimizacao no disco."""

import json
from pathlib import Path
from typing import Any

from infrastructure.logging_and_config.settings import get_state_dir


class SessionStore:
    """Gerencia leitura/escrita de sessoes em %APPDATA%/Zerphyx/state/."""

    def __init__(self, state_dir: str | Path | None = None) -> None:
        self._state_dir = Path(state_dir) if state_dir is not None else get_state_dir()
        self._state_dir.mkdir(parents=True, exist_ok=True)

    def save(self, session_data: dict[str, Any]) -> Path:
        session_id = session_data["id"]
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
