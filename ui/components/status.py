"""Badge de status reutilizavel."""

from PyQt6.QtCore import Qt
from PyQt6.QtWidgets import QLabel

from ui.themes.tokens import COLORS, RADIUS, SPACING, TYPOGRAPHY

_STATUS_COLORS: dict[str, str] = {
    "default": COLORS["text_secondary"],
    "info": COLORS["state_info"],
    "warning": COLORS["state_warning"],
    "success": COLORS["state_success"],
}


class StatusBadge(QLabel):
    """Exibe o estado atual do sistema com codificacao visual."""

    def __init__(self, text: str) -> None:
        super().__init__(text)
        self.setObjectName("statusLabel")
        self.setAlignment(Qt.AlignmentFlag.AlignCenter)
        self._state = "default"
        self._apply_style()

    def set_state(self, state: str) -> None:
        """Atualiza a variacao visual do status."""
        if state not in _STATUS_COLORS:
            state = "default"
        self._state = state
        self._apply_style()

    def _apply_style(self) -> None:
        color = _STATUS_COLORS[self._state]
        self.setStyleSheet(
            f"""
            QLabel#statusLabel {{
                font-size: {TYPOGRAPHY["size_md"]};
                color: {color};
                background-color: transparent;
                border: none;
                border-radius: {RADIUS["md"]}px;
                padding: {SPACING["xs"]}px;
                font-weight: 600;
                letter-spacing: 1px;
            }}
            """
        )
