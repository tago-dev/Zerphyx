"""Containers de card reutilizaveis."""

from PyQt6.QtWidgets import QFrame, QVBoxLayout, QWidget

from ui.themes.tokens import COLORS, RADIUS, SPACING


class Card(QFrame):
    """Card com borda suave para agrupar conteudo."""

    def __init__(
        self, *, object_name: str = "appCard", transparent: bool = False
    ) -> None:
        super().__init__()
        self.setObjectName(object_name)

        if transparent:
            self.setStyleSheet(
                f"""
                QFrame#{object_name} {{
                    background-color: transparent;
                    border: none;
                }}
                """
            )
        else:
            self.setStyleSheet(
                f"""
                QFrame#{object_name} {{
                    background-color: {COLORS["surface_card"]};
                    border: 1px solid {COLORS["border_soft"]};
                    border-radius: {RADIUS["lg"]}px;
                }}
                """
            )

        self._layout = QVBoxLayout(self)
        self._layout.setContentsMargins(
            SPACING["md"], SPACING["md"], SPACING["md"], SPACING["md"]
        )
        self._layout.setSpacing(SPACING["sm"])

    @property
    def content_layout(self) -> QVBoxLayout:
        """Retorna o layout interno do card."""
        return self._layout

    def add_widget(self, widget: QWidget) -> None:
        """Adiciona um widget ao conteudo interno."""
        self._layout.addWidget(widget)
