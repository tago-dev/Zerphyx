"""Widget de Limpeza do Sistema para o Zerphyx."""

import json
from datetime import datetime
from PyQt6.QtCore import Qt, QThread, pyqtSignal, pyqtSlot
from PyQt6.QtWidgets import (
    QFrame,
    QHBoxLayout,
    QLabel,
    QPushButton,
    QScrollArea,
    QSizePolicy,
    QVBoxLayout,
    QWidget,
)

from application.controllers import OptimizationController
from ui.components import Card, ToggleSwitch
from ui.themes.tokens import COLORS, RADIUS, SPACING, TYPOGRAPHY
from infrastructure.logging_and_config.settings import get_state_dir


class _CleanupWorker(QThread):
    """Executa a limpeza de arquivos em uma thread separada para não travar a UI."""

    finished = pyqtSignal(dict)

    def __init__(self, controller: OptimizationController, options: dict) -> None:
        super().__init__()
        self._controller = controller
        self._options = options

    def run(self) -> None:
        results = {}
        try:
            if self._options.get("temp"):
                results["temp"] = self._controller.clean_temp_files()
            if self._options.get("prefetch"):
                results["prefetch"] = self._controller.clean_prefetch()
            if self._options.get("recycle"):
                results["recycle"] = self._controller.empty_recycle_bin()
            if self._options.get("update"):
                results["update"] = self._controller.clean_windows_update_cache()
            if self._options.get("thumb"):
                results["thumb"] = self._controller.clean_thumbnail_cache()
        except Exception as exc:
            results["error"] = str(exc)
        self.finished.emit(results)


class LimpezaWidget(QWidget):
    """Widget de Limpeza de disco e arquivos temporários do Zerphyx."""

    def __init__(self, controller: OptimizationController) -> None:
        super().__init__()
        self._controller = controller
        self._worker = None
        self._state_path = get_state_dir() / "cleanup_state.json"
        
        self._build_ui()
        self._load_last_cleanup_state()

    def _build_ui(self) -> None:
        outer = QVBoxLayout(self)
        outer.setContentsMargins(0, 0, 0, 0)
        outer.setSpacing(0)

        # Scroll Area principal
        scroll = QScrollArea()
        scroll.setObjectName("cleanupScroll")
        scroll.setWidgetResizable(True)
        scroll.setHorizontalScrollBarPolicy(Qt.ScrollBarPolicy.ScrollBarAlwaysOff)
        scroll.setStyleSheet("QScrollArea#cleanupScroll { border: none; background: transparent; }")
        outer.addWidget(scroll)

        # Container interno de conteúdo
        content = QWidget()
        content.setObjectName("cleanupContent")
        content.setSizePolicy(QSizePolicy.Policy.Expanding, QSizePolicy.Policy.Preferred)
        scroll.setWidget(content)

        layout = QVBoxLayout(content)
        layout.setContentsMargins(
            SPACING["xxl"], SPACING["lg"], SPACING["xxl"], SPACING["lg"]
        )
        layout.setSpacing(SPACING["md"])

        # 1. CARD: Cabeçalho com o status da última limpeza
        self._build_header_card(layout)

        # 2. CARD: Opções de limpeza
        self._build_options_card(layout)

        # 3. Action layout: Botão no canto inferior direito
        self._build_action_button(layout)

        layout.addStretch(1)

        # Stylesheet customizado para o widget de limpeza
        self.setStyleSheet(
            f"""
            QWidget#cleanupContent {{
                background-color: transparent;
            }}
            #cleanupTitle {{
                font-size: 20px;
                font-weight: 700;
                color: {COLORS["text_primary"]};
                background-color: transparent;
            }}
            #cleanupSub {{
                font-size: 13px;
                color: {COLORS["text_secondary"]};
                background-color: transparent;
            }}
            #cleanBtn {{
                font-size: 14px;
                font-weight: 700;
                color: {COLORS["bg_primary"]};
                background-color: {COLORS["accent_primary"]};
                border: none;
                border-radius: {RADIUS["md"]}px;
                padding: 12px 28px;
            }}
            #cleanBtn:hover {{
                background-color: {COLORS["accent_primary_hover"]};
            }}
            #cleanBtn:pressed {{
                background-color: {COLORS["accent_primary_pressed"]};
            }}
            #cleanBtn:disabled {{
                background-color: {COLORS["accent_secondary"]};
                color: {COLORS["text_disabled"]};
            }}
            """
        )

    def _build_header_card(self, parent_layout: QVBoxLayout) -> None:
        self._header_card = Card(object_name="cleanupHeaderCard")
        self._header_card.setStyleSheet(
            f"""
            QFrame#cleanupHeaderCard {{
                background-color: {COLORS["surface_card_alt"]};
                border: 1px solid {COLORS["border_soft"]};
                border-radius: {RADIUS["md"]}px;
            }}
            """
        )
        card_layout = self._header_card.content_layout
        card_layout.setContentsMargins(SPACING["lg"], SPACING["md"], SPACING["lg"], SPACING["md"])
        
        info_layout = QVBoxLayout()
        info_layout.setContentsMargins(0, 0, 0, 0)
        info_layout.setSpacing(4)

        title = QLabel("Limpeza do Sistema")
        title.setObjectName("cleanupTitle")
        info_layout.addWidget(title)

        self._last_clean_lbl = QLabel("Última limpeza: Ainda não foi limpo")
        self._last_clean_lbl.setObjectName("cleanupSub")
        info_layout.addWidget(self._last_clean_lbl)

        card_layout.addLayout(info_layout)
        parent_layout.addWidget(self._header_card)

    def _create_row(self, title: str, description: str, switch: ToggleSwitch) -> QWidget:
        row = QWidget()
        layout = QHBoxLayout(row)
        layout.setContentsMargins(0, SPACING["xs"], 0, SPACING["xs"])
        layout.setSpacing(SPACING["md"])

        text_container = QWidget()
        text_layout = QVBoxLayout(text_container)
        text_layout.setContentsMargins(0, 0, 0, 0)
        text_layout.setSpacing(2)

        lbl_title = QLabel(title)
        lbl_title.setStyleSheet(
            f"color: {COLORS['text_primary']}; font-size: {TYPOGRAPHY['size_sm']}; font-weight: 600; background-color: transparent;"
        )
        text_layout.addWidget(lbl_title)

        lbl_desc = QLabel(description)
        lbl_desc.setWordWrap(True)
        lbl_desc.setStyleSheet(
            f"color: {COLORS['text_muted']}; font-size: {TYPOGRAPHY['size_xs']}; background-color: transparent;"
        )
        text_layout.addWidget(lbl_desc)

        layout.addWidget(text_container, stretch=1)
        layout.addWidget(switch, alignment=Qt.AlignmentFlag.AlignVCenter)
        return row

    def _build_options_card(self, parent_layout: QVBoxLayout) -> None:
        self._options_card = Card(object_name="cleanupOptionsCard")
        parent_layout.addWidget(self._options_card)

        # 1. Temporários
        self._sw_temp = ToggleSwitch()
        self._sw_temp.setChecked(True)
        self._options_card.add_widget(
            self._create_row(
                "Limpar Arquivos Temporários",
                "Remover arquivos temporários do sistema e do usuário.",
                self._sw_temp,
            )
        )

        # 2. Prefetch
        self._sw_prefetch = ToggleSwitch()
        self._sw_prefetch.setChecked(True)
        self._options_card.add_widget(
            self._create_row(
                "Limpar Arquivos Prefetch",
                "Excluir arquivos da pasta Prefetch do Windows.",
                self._sw_prefetch,
            )
        )

        # 3. Lixeira
        self._sw_recycle = ToggleSwitch()
        self._sw_recycle.setChecked(False) # Padrão desativado por segurança ("Perigoso")
        self._options_card.add_widget(
            self._create_row(
                "Esvaziar Lixeira (Perigoso)",
                "Remover permanentemente arquivos da Lixeira.",
                self._sw_recycle,
            )
        )

        # 4. Windows Update
        self._sw_update = ToggleSwitch()
        self._sw_update.setChecked(True)
        self._options_card.add_widget(
            self._create_row(
                "Limpar Cache do Windows Update",
                "Remover arquivos de instalação baixados do Windows Update.",
                self._sw_update,
            )
        )

        # 5. Miniaturas
        self._sw_thumb = ToggleSwitch()
        self._sw_thumb.setChecked(True)
        self._options_card.add_widget(
            self._create_row(
                "Limpar Cache de Miniaturas",
                "Remover imagens em miniatura armazenadas em cache usadas pelo Explorador de Arquivos.",
                self._sw_thumb,
            )
        )

    def _build_action_button(self, parent_layout: QVBoxLayout) -> None:
        btn_container = QWidget()
        btn_layout = QHBoxLayout(btn_container)
        btn_layout.setContentsMargins(0, SPACING["md"], 0, 0)
        btn_layout.addStretch(1)

        self._btn_clear = QPushButton("Limpar Selecionados")
        self._btn_clear.setObjectName("cleanBtn")
        self._btn_clear.setCursor(Qt.CursorShape.PointingHandCursor)
        self._btn_clear.clicked.connect(self._on_clear_clicked)
        btn_layout.addWidget(self._btn_clear)

        parent_layout.addWidget(btn_container)

    @pyqtSlot()
    def _on_clear_clicked(self) -> None:
        options = {
            "temp": self._sw_temp.isChecked(),
            "prefetch": self._sw_prefetch.isChecked(),
            "recycle": self._sw_recycle.isChecked(),
            "update": self._sw_update.isChecked(),
            "thumb": self._sw_thumb.isChecked(),
        }

        # Se nenhuma opção estiver marcada, não executa nada
        if not any(options.values()):
            return

        self._btn_clear.setEnabled(False)
        self._btn_clear.setText("Limpando...")
        self._last_clean_lbl.setText("Executando tarefas de limpeza de disco...")

        self._worker = _CleanupWorker(self._controller, options)
        self._worker.finished.connect(self._on_cleanup_finished)
        self._worker.start()

    @pyqtSlot(dict)
    def _on_cleanup_finished(self, results: dict) -> None:
        # Re-habilita os botões
        self._btn_clear.setEnabled(True)
        self._btn_clear.setText("Limpar Selecionados")

        if "error" in results:
            self._last_clean_lbl.setText(f"Erro ao limpar: {results['error']}")
            return

        # Monta a data/hora atual
        now = datetime.now()
        date_str = now.strftime("%d/%m/%Y às %H:%M")
        status_text = f"Última limpeza: Hoje ({date_str})"
        self._last_clean_lbl.setText(status_text)
        
        # Persiste o status
        self._save_cleanup_state(status_text)

    def _load_last_cleanup_state(self) -> None:
        try:
            if self._state_path.exists():
                with open(self._state_path, "r", encoding="utf-8") as f:
                    state = json.load(f)
                    text = state.get("last_cleanup", "Última limpeza: Ainda não foi limpo")
                    self._last_clean_lbl.setText(text)
        except Exception:
            pass

    def _save_cleanup_state(self, status_text: str) -> None:
        try:
            state = {"last_cleanup": status_text}
            with open(self._state_path, "w", encoding="utf-8") as f:
                json.dump(state, f, ensure_ascii=False, indent=2)
        except Exception:
            pass
