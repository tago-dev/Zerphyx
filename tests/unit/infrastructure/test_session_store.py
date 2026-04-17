"""Testes unitarios para SessionStore e integridade de sessao."""

import json

import pytest

from infrastructure.logging_and_config.session_store import (
    SessionStore,
    compute_session_hash,
    verify_session_integrity,
)


@pytest.fixture
def store(tmp_path):
    return SessionStore(state_dir=tmp_path)


def _sample(**overrides):
    data = {
        "id": "abc-123",
        "status": "active",
        "started_at": "2025-01-01T00:00:00",
        "applied_actions": [],
        "snapshot_reference": "state/session_abc-123.json",
        "integrity_hash": None,
        "snapshot": {"power_plan_before": "guid-1", "process_priorities_before": {}},
    }
    data.update(overrides)
    return data


class TestComputeSessionHash:
    def test_hash_is_deterministic(self):
        data = _sample()
        assert compute_session_hash(data) == compute_session_hash(data)

    def test_hash_ignores_integrity_field(self):
        data = _sample()
        h1 = compute_session_hash(data)
        data["integrity_hash"] = "whatever"
        h2 = compute_session_hash(data)
        assert h1 == h2

    def test_hash_changes_when_snapshot_changes(self):
        a = _sample()
        b = _sample()
        b["snapshot"]["power_plan_before"] = "guid-2"
        assert compute_session_hash(a) != compute_session_hash(b)

    def test_hash_is_key_order_independent(self):
        a = _sample(snapshot={"a": 1, "b": 2})
        b = _sample(snapshot={"b": 2, "a": 1})
        assert compute_session_hash(a) == compute_session_hash(b)


class TestSessionStoreIntegrity:
    def test_save_populates_integrity_hash(self, store):
        data = _sample()
        store.save(data)
        assert data["integrity_hash"] == compute_session_hash(data)

    def test_saved_file_verifies_ok(self, store):
        data = _sample()
        store.save(data)
        assert store.verify(data["id"]) is True

    def test_update_snapshot_recomputes_hash(self, store):
        data = _sample()
        store.save(data)
        original_hash = data["integrity_hash"]
        store.update_snapshot(data["id"], {"power_plan_before": "guid-2"})
        reloaded = store.load(data["id"])
        assert reloaded["integrity_hash"] != original_hash
        assert verify_session_integrity(reloaded) is True

    def test_update_status_recomputes_hash(self, store):
        data = _sample()
        store.save(data)
        store.update_status(data["id"], "restored")
        reloaded = store.load(data["id"])
        assert reloaded["status"] == "restored"
        assert verify_session_integrity(reloaded) is True

    def test_tampering_is_detected(self, store, tmp_path):
        data = _sample()
        store.save(data)
        path = tmp_path / f"session_{data['id']}.json"
        payload = json.loads(path.read_text(encoding="utf-8"))
        payload["snapshot"]["power_plan_before"] = "tampered-guid"
        path.write_text(json.dumps(payload), encoding="utf-8")
        assert store.verify(data["id"]) is False

    def test_verify_returns_false_for_missing_session(self, store):
        assert store.verify("does-not-exist") is False

    def test_verify_returns_false_without_stored_hash(self):
        assert verify_session_integrity(_sample(integrity_hash=None)) is False
