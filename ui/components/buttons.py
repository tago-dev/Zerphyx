"""Componentes de botoes reutilizaveis."""

from PyQt6.QtCore import Qt
from PyQt6.QtWidgets import QPushButton

from ui.themes.tokens import COLORS, RADIUS, TYPOGRAPHY


class PrimaryButton(QPushButton):
    """Botao CTA principal com estado ativo/desativo."""

    def __init__(self, text: str) -> None:
        super().__init__(text)
        self.setObjectName("competitiveBtn")
        self.setCursor(Qt.CursorShape.PointingHandCursor)
        self.setMinimumHeight(58)
        self._active = False
        self._apply_style()

    def set_active_mode(self, active: bool) -> None:
        """Alterna o estilo entre estado normal e ativo."""
        self._active = active
        self._apply_style()

    def _apply_style(self) -> None:
        if self._active:
            bg = COLORS["danger"]
            hover = COLORS["danger_hover"]
            pressed = COLORS["danger_pressed"]
            shadow = COLORS["danger_shadow"]
            text = COLORS["text_primary"]
        else:
            bg = COLORS["accent_primary"]
            hover = COLORS["accent_primary_hover"]
            pressed = COLORS["accent_primary_pressed"]
            shadow = COLORS["accent_shadow"]
            text = COLORS["bg_primary"]

        self.setStyleSheet(
            f"""
            QPushButton {{
                font-size: {TYPOGRAPHY["size_lg"]};
                font-weight: 700;
                letter-spacing: 1px;
                color: {text};
                background-color: {bg};
                border: none;
                border-bottom: 5px solid {shadow};
                border-radius: {RADIUS["pill"]}px;
                padding: 0 24px;
            }}
            QPushButton:hover {{
                background-color: {hover};
            }}
            QPushButton:pressed {{
                background-color: {pressed};
                border-bottom: 3px solid {shadow};
                padding-top: 2px;
            }}
            QPushButton:disabled {{
                background-color: {COLORS["accent_secondary"]};
                color: {COLORS["text_disabled"]};
                border-bottom: 4px solid {COLORS["border_soft"]};
            }}
            """
        )
