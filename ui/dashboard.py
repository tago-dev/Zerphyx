"""Dashboard de métricas do Zerphyx."""

from __future__ import annotations

from datetime import datetime, timezone
from typing import Any

import psutil
from PyQt6.QtCore import Qt, QTimer
from PyQt6.QtWidgets import (
    QHBoxLayout,
    QLabel,
    QProgressBar,
    QScrollArea,
    QSizePolicy,
    QVBoxLayout,
    QWidget,
)

from infrastructure.logging_and_config.session_store import SessionStore
from infrastructure.logging_and_config.settings import (
    COMPETITIVE_TUNABLE_SERVICES,
    POWER_PLAN_HIGH_PERFORMANCE,
    REGISTRY_TWEAKS,
)
from ui.components import Card
from ui.themes.tokens import COLORS, RADIUS, SPACING, TYPOGRAPHY


def _format_date(iso: str) -> str:
    try:
        dt = datetime.fromisoformat(iso).replace(tzinfo=timezone.utc)
        return dt.strftime("%d/%m/%Y %H:%M")
    except Exception:
        return iso[:16]


def _truncate_id(session_id: str) -> str:
    return session_id[:8].upper()


def _status_color(status: str) -> str:
    return {
        "active": COLORS["accent_primary"],
        "restored": COLORS["text_muted"],
        "failed": COLORS["danger"],
    }.get(status, COLORS["text_secondary"])


class _MetricRow(QWidget):
    """Linha de métrica: label + progress bar + valor %."""

    def __init__(self, label: str) -> None:
        super().__init__()
        layout = QHBoxLayout(self)
        layout.setContentsMargins(0, 0, 0, 0)
        layout.setSpacing(SPACING["sm"])

        self._name = QLabel(label)
        self._name.setObjectName("metricLabel")
        self._name.setFixedWidth(40)
        layout.addWidget(self._name)

        self._bar = QProgressBar()
        self._bar.setObjectName("metricBar")
        self._bar.setRange(0, 100)
        self._bar.setValue(0)
        self._bar.setTextVisible(False)
        self._bar.setFixedHeight(14)
        layout.addWidget(self._bar, stretch=1)

        self._value = QLabel("0%")
        self._value.setObjectName("metricValue")
        self._value.setFixedWidth(38)
        self._value.setAlignment(Qt.AlignmentFlag.AlignRight | Qt.AlignmentFlag.AlignVCenter)
        layout.addWidget(self._value)

    def update_value(self, pct: float) -> None:
        v = int(pct)
        self._bar.setValue(v)
        self._value.setText(f"{v}%")

        if v >= 90:
            color = COLORS["danger"]
        elif v >= 70:
            color = COLORS["state_warning"]
        else:
            color = COLORS["accent_primary"]

        self._bar.setStyleSheet(
            f"""
            QProgressBar#metricBar {{
                background-color: {COLORS["surface_elevated"]};
                border: 1px solid {COLORS["border_soft"]};
                border-radius: {RADIUS["sm"]}px;
            }}
            QProgressBar#metricBar::chunk {{
                background-color: {color};
                border-radius: {RADIUS["sm"]}px;
            }}
            """
        )


class _MetricsCard(QWidget):
    """Card de métricas ao vivo com CPU e RAM."""

    def __init__(self) -> None:
        super().__init__()
        card = Card(object_name="dashCard")
        outer = QVBoxLayout(self)
        outer.setContentsMargins(0, 0, 0, 0)
        outer.addWidget(card)

        title = QLabel("SISTEMA")
        title.setObjectName("sectionTitle")
        card.add_widget(title)

        self._cpu = _MetricRow("CPU")
        card.add_widget(self._cpu)

        self._ram = _MetricRow("RAM")
        card.add_widget(self._ram)

        self._timer = QTimer(self)
        self._timer.timeout.connect(self._refresh)
        self._timer.start(2000)
        self._refresh()

    def _refresh(self) -> None:
        cpu = psutil.cpu_percent(interval=None)
        mem = psutil.virtual_memory()
        self._cpu.update_value(cpu)
        self._ram.update_value(mem.percent)

    def stop(self) -> None:
        self._timer.stop()

    def start(self) -> None:
        if not self._timer.isActive():
            self._timer.start(2000)


class _SessionHistoryCard(QWidget):
    """Card com histórico das últimas sessões."""

    def __init__(self) -> None:
        super().__init__()
        self._card = Card(object_name="dashCard")
        outer = QVBoxLayout(self)
        outer.setContentsMargins(0, 0, 0, 0)
        outer.addWidget(self._card)

        title = QLabel("HISTÓRICO")
        title.setObjectName("sectionTitle")
        self._card.add_widget(title)

        self._rows_widget = QWidget()
        self._rows_layout = QVBoxLayout(self._rows_widget)
        self._rows_layout.setContentsMargins(0, 0, 0, 0)
        self._rows_layout.setSpacing(SPACING["xs"])
        self._card.add_widget(self._rows_widget)

    def load(self, sessions: list[dict[str, Any]]) -> None:
        while self._rows_layout.count():
            item = self._rows_layout.takeAt(0)
            if item.widget():
                item.widget().deleteLater()

        if not sessions:
            empty = QLabel("Nenhuma sessão encontrada.")
            empty.setObjectName("metricLabel")
            self._rows_layout.addWidget(empty)
            return

        for session in sessions[:10]:
            row = QWidget()
            row_layout = QHBoxLayout(row)
            row_layout.setContentsMargins(0, 0, 0, 0)
            row_layout.setSpacing(SPACING["sm"])

            id_label = QLabel(_truncate_id(session.get("id", "?")))
            id_label.setObjectName("sessionId")
            id_label.setFixedWidth(64)
            row_layout.addWidget(id_label)

            status = session.get("status", "unknown")
            status_label = QLabel(status.upper())
            status_label.setObjectName("sessionStatus")
            color = _status_color(status)
            status_label.setStyleSheet(
                f"color: {color}; font-size: {TYPOGRAPHY['size_xs']}; font-weight: 600;"
            )
            status_label.setFixedWidth(72)
            row_layout.addWidget(status_label)

            date_str = _format_date(session.get("started_at", ""))
            date_label = QLabel(date_str)
            date_label.setObjectName("metricLabel")
            date_label.setAlignment(Qt.AlignmentFlag.AlignRight | Qt.AlignmentFlag.AlignVCenter)
            row_layout.addWidget(date_label, stretch=1)

            self._rows_layout.addWidget(row)


class _CompareRow(QWidget):
    """Linha de comparação: nome + valor antes → valor depois."""

    def __init__(self, name: str, before: str, after: str) -> None:
        super().__init__()
        layout = QHBoxLayout(self)
        layout.setContentsMargins(0, 0, 0, 0)
        layout.setSpacing(SPACING["xs"])

        name_label = QLabel(name)
        name_label.setObjectName("compareKey")
        name_label.setFixedWidth(160)
        name_label.setWordWrap(True)
        layout.addWidget(name_label)

        before_label = QLabel(before)
        before_label.setObjectName("compareBefore")
        before_label.setWordWrap(True)
        layout.addWidget(before_label, stretch=1)

        arrow = QLabel("→")
        arrow.setObjectName("compareArrow")
        arrow.setFixedWidth(16)
        arrow.setAlignment(Qt.AlignmentFlag.AlignCenter)
        layout.addWidget(arrow)

        after_label = QLabel(after)
        after_label.setObjectName("compareAfter")
        after_label.setWordWrap(True)
        layout.addWidget(after_label, stretch=1)


class _CompareCard(QWidget):
    """Card de comparação antes/depois da última sessão."""

    def __init__(self) -> None:
        super().__init__()
        self._card = Card(object_name="dashCard")
        outer = QVBoxLayout(self)
        outer.setContentsMargins(0, 0, 0, 0)
        outer.addWidget(self._card)

        self._title = QLabel("ANTES vs. DEPOIS")
        self._title.setObjectName("sectionTitle")
        self._card.add_widget(self._title)

        self._header_row = _CompareRow("", "ANTES", "DEPOIS")
        self._card.add_widget(self._header_row)

        self._rows_widget = QWidget()
        self._rows_layout = QVBoxLayout(self._rows_widget)
        self._rows_layout.setContentsMargins(0, 0, 0, 0)
        self._rows_layout.setSpacing(SPACING["xs"])
        self._card.add_widget(self._rows_widget)

    def load(self, session: dict[str, Any] | None) -> None:
        while self._rows_layout.count():
            item = self._rows_layout.takeAt(0)
            if item.widget():
                item.widget().deleteLater()

        if not session:
            self._rows_layout.addWidget(QLabel("Sem dados de sessão."))
            return

        snapshot = session.get("snapshot", {})

        power_before = snapshot.get("power_plan_before") or "—"
        if power_before and len(power_before) > 8:
            power_before = power_before[:8] + "..."
        self._rows_layout.addWidget(
            _CompareRow(
                "Plano de energia",
                power_before,
                "High Perf.",
            )
        )

        reg_snap = snapshot.get("registry_snapshot", {})
        reg_values: dict[str, Any] = reg_snap.get("values", {}) if isinstance(reg_snap, dict) else {}

        for tweak in REGISTRY_TWEAKS:
            hive, sub_key, value_name = tweak.hive, tweak.sub_key, tweak.value_name
            new_val = tweak.value
            key_id = f"{hive}|{sub_key}|{value_name}"
            entry = reg_values.get(key_id, {})
            if isinstance(entry, dict):
                before_val = entry.get("value")
                existed = entry.get("existed", False)
                before_str = str(before_val) if existed and before_val is not None else "ausente"
            else:
                before_str = "—"
            self._rows_layout.addWidget(
                _CompareRow(value_name, before_str, str(new_val))
            )

        svc_snap = snapshot.get("service_snapshot", {})
        svc_values: dict[str, Any] = svc_snap.get("services", {}) if isinstance(svc_snap, dict) else {}

        for svc_name in COMPETITIVE_TUNABLE_SERVICES:
            entry = svc_values.get(svc_name)
            if isinstance(entry, dict):
                st = entry.get("start_type", "?")
                running = entry.get("running", False)
                before_str = f"{st} / {'on' if running else 'off'}"
            else:
                before_str = "—"
            self._rows_layout.addWidget(
                _CompareRow(svc_name, before_str, "DISABLED / off")
            )


class DashboardWidget(QWidget):
    """Dashboard com métricas ao vivo, histórico e comparativo."""

    def __init__(self) -> None:
        super().__init__()
        self._store = SessionStore()
        self._build_ui()

    def _build_ui(self) -> None:
        outer = QVBoxLayout(self)
        outer.setContentsMargins(0, 0, 0, 0)
        outer.setSpacing(0)

        scroll = QScrollArea()
        scroll.setObjectName("dashScroll")
        scroll.setWidgetResizable(True)
        scroll.setHorizontalScrollBarPolicy(Qt.ScrollBarPolicy.ScrollBarAlwaysOff)
        scroll.setStyleSheet("QScrollArea#dashScroll { border: none; background: transparent; }")
        outer.addWidget(scroll)

        content = QWidget()
        content.setSizePolicy(QSizePolicy.Policy.Expanding, QSizePolicy.Policy.Preferred)
        scroll.setWidget(content)

        main_layout = QHBoxLayout(content)
        main_layout.setContentsMargins(SPACING["xxl"], SPACING["lg"], SPACING["xxl"], SPACING["lg"])
        main_layout.setSpacing(SPACING["xl"])

        # Left Column: Metrics and History
        left_widget = QWidget()
        left_layout = QVBoxLayout(left_widget)
        left_layout.setContentsMargins(0, 0, 0, 0)
        left_layout.setSpacing(SPACING["md"])

        self._metrics_card = _MetricsCard()
        left_layout.addWidget(self._metrics_card)

        self._history_card = _SessionHistoryCard()
        left_layout.addWidget(self._history_card)

        left_layout.addStretch(1)
        main_layout.addWidget(left_widget, stretch=4)

        # Right Column: Comparison Card (Before vs After)
        right_widget = QWidget()
        right_layout = QVBoxLayout(right_widget)
        right_layout.setContentsMargins(0, 0, 0, 0)
        right_layout.setSpacing(SPACING["md"])

        self._compare_card = _CompareCard()
        right_layout.addWidget(self._compare_card)

        right_layout.addStretch(1)
        main_layout.addWidget(right_widget, stretch=6)

    def refresh(self) -> None:
        """Recarrega dados de sessão e reinicia métricas ao vivo."""
        self._metrics_card.start()
        sessions = self._store.load_all()
        self._history_card.load(sessions)
        latest = sessions[0] if sessions else None
        self._compare_card.load(latest)
