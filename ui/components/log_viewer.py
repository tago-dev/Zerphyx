"""Componente de log padronizado para a UI."""

from PyQt6.QtWidgets import QTextEdit

from ui.themes.tokens import COLORS, RADIUS, SPACING, TYPOGRAPHY


class LogViewer(QTextEdit):
    """Caixa de log somente leitura com estilo unificado."""

    def __init__(self) -> None:
        super().__init__()
        self.setObjectName("logArea")
        self.setReadOnly(True)
        self.setMinimumHeight(210)
        self.setStyleSheet(
            f"""
            QTextEdit#logArea {{
                font-size: {TYPOGRAPHY["size_xs"]};
                font-family: {TYPOGRAPHY["font_mono"]};
                color: {COLORS["text_secondary"]};
                background-color: {COLORS["surface_elevated"]};
                border: 1px solid {COLORS["border_soft"]};
                border-radius: {RADIUS["lg"]}px;
                padding: {SPACING["md"]}px;
            }}
            """
        )

    def append_entry(self, message: str) -> None:
        """Adiciona uma nova entrada de log."""
        self.append(message)
