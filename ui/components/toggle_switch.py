"""Chave de alternancia (toggle switch) premium e animada."""

from PyQt6.QtCore import QPropertyAnimation, QRect, Qt, pyqtProperty
from PyQt6.QtGui import QBrush, QColor, QPainter, QPen
from PyQt6.QtWidgets import QAbstractButton

from ui.themes.tokens import COLORS


class ToggleSwitch(QAbstractButton):
    """Botão toggle com design cyberpunk neon e animação suave."""

    def __init__(self, parent: QAbstractButton | None = None) -> None:
        super().__init__(parent)
        self.setCheckable(True)
        self.setCursor(Qt.CursorShape.PointingHandCursor)
        self._thumb_pos = 3.0
        
        self._animation = QPropertyAnimation(self, b"thumb_pos", self)
        self._animation.setDuration(120)
        self.setFixedSize(46, 24)

    @pyqtProperty(float)
    def thumb_pos(self) -> float:
        """Posição horizontal atual do thumb/deslizador."""
        return self._thumb_pos

    @thumb_pos.setter
    def thumb_pos(self, pos: float) -> None:
        self._thumb_pos = pos
        self.update()

    def nextCheckState(self) -> None:
        self.setChecked(not self.isChecked())

    def setChecked(self, checked: bool) -> None:
        super().setChecked(checked)
        self._animation.stop()
        if checked:
            self._animation.setStartValue(self._thumb_pos)
            self._animation.setEndValue(25.0)
        else:
            self._animation.setStartValue(self._thumb_pos)
            self._animation.setEndValue(3.0)
        self._animation.start()

    def paintEvent(self, event) -> None:
        p = QPainter(self)
        p.setRenderHint(QPainter.RenderHint.Antialiasing)

        # Cores baseadas nas tokens visuais
        if self.isChecked():
            track_color = QColor(COLORS["accent_primary"])
            thumb_color = QColor(COLORS["bg_primary"])
            border_color = QColor(COLORS["accent_primary"])
        else:
            track_color = QColor(COLORS["bg_tertiary"])
            thumb_color = QColor(COLORS["text_muted"])
            border_color = QColor(COLORS["border_soft"])

        # Desenha o trilho/fundo
        p.setPen(QPen(border_color, 1))
        p.setBrush(QBrush(track_color))
        p.drawRoundedRect(0, 0, self.width(), self.height(), self.height() / 2, self.height() / 2)

        # Desenha o deslizador/thumb circular
        p.setPen(Qt.PenStyle.NoPen)
        p.setBrush(QBrush(thumb_color))
        r = self.height() - 6
        p.drawEllipse(int(self._thumb_pos), 3, r, r)
        p.end()
