"""Base visual para futuras telas do app shell."""

from PyQt6.QtCore import Qt
from PyQt6.QtWidgets import QLabel, QVBoxLayout, QWidget

from ui.components import Card, StatusBadge
from ui.themes import SPACING


class DashboardShell(QWidget):
    """Template de dashboard alinhado ao design system."""

    def __init__(self) -> None:
        super().__init__()
        self._build_ui()

    def _build_ui(self) -> None:
        root = QVBoxLayout(self)
        root.setContentsMargins(
            SPACING["xxl"], SPACING["xxl"], SPACING["xxl"], SPACING["xxl"]
        )
        root.setSpacing(SPACING["lg"])

        header = Card(object_name="headerCard")
        title = QLabel("DASHBOARD")
        title.setObjectName("title")
        title.setAlignment(Qt.AlignmentFlag.AlignCenter)
        header.add_widget(title)
        root.addWidget(header)

        status = StatusBadge("SHELL READY")
        status.set_state("info")
        root.addWidget(status)
