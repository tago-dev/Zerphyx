"""Widget de configurações do Zerphyx."""

from PyQt6.QtCore import Qt, pyqtSlot
from PyQt6.QtWidgets import (
    QComboBox,
    QFrame,
    QHBoxLayout,
    QLabel,
    QScrollArea,
    QSizePolicy,
    QVBoxLayout,
    QWidget,
)

from application.controllers import OptimizationController
from infrastructure.logging_and_config.settings import GAME_PROCESSES
from ui.components import Card, ToggleSwitch
from ui.themes.tokens import COLORS, RADIUS, SPACING, TYPOGRAPHY


class SettingsWidget(QWidget):
    """Tela de configurações premium do Zerphyx."""

    def __init__(self, controller: OptimizationController) -> None:
        super().__init__()
        self._controller = controller
        self._build_ui()
        self.refresh()

    def _build_ui(self) -> None:
        outer = QVBoxLayout(self)
        outer.setContentsMargins(0, 0, 0, 0)
        outer.setSpacing(0)

        # Scroll Area principal
        scroll = QScrollArea()
        scroll.setObjectName("settingsScroll")
        scroll.setWidgetResizable(True)
        scroll.setHorizontalScrollBarPolicy(Qt.ScrollBarPolicy.ScrollBarAlwaysOff)
        scroll.setStyleSheet(
            """
            QScrollArea#settingsScroll {
                border: none;
                background: transparent;
            }
            """
        )
        outer.addWidget(scroll)

        # Container interno de conteúdo
        content = QWidget()
        content.setObjectName("settingsContent")
        content.setSizePolicy(QSizePolicy.Policy.Expanding, QSizePolicy.Policy.Preferred)
        scroll.setWidget(content)

        main_layout = QHBoxLayout(content)
        main_layout.setContentsMargins(
            SPACING["xxl"], SPACING["lg"], SPACING["xxl"], SPACING["lg"]
        )
        main_layout.setSpacing(SPACING["xl"])

        # Left Column Layout for Global / Custom Settings
        left_widget = QWidget()
        self._left_layout = QVBoxLayout(left_widget)
        self._left_layout.setContentsMargins(0, 0, 0, 0)
        self._left_layout.setSpacing(SPACING["md"])

        # Right Column Layout for Game Profiles
        right_widget = QWidget()
        self._right_layout = QVBoxLayout(right_widget)
        self._right_layout.setContentsMargins(0, 0, 0, 0)
        self._right_layout.setSpacing(SPACING["md"])

        main_layout.addWidget(left_widget, stretch=5)
        main_layout.addWidget(right_widget, stretch=5)

        # 1. CARD: Automação de Inicialização
        self._build_autostart_card()

        # 2. CARD: Perfil Padrão Global
        self._build_global_profile_card()

        # 3. CARD: Custom Settings (Switches interativos neon)
        self._build_custom_settings_card()

        # 4. CARD: Perfis de Jogos Cadastrados
        self._build_game_profiles_card()

        self._left_layout.addStretch(1)
        self._right_layout.addStretch(1)

        # Stylesheet premium para Dropdowns (QComboBox)
        self.setStyleSheet(
            f"""
            QWidget#settingsContent {{
                background-color: transparent;
            }}
            QComboBox {{
                background-color: {COLORS["bg_secondary"]};
                color: {COLORS["text_primary"]};
                border: 1px solid {COLORS["border_soft"]};
                border-radius: {RADIUS["sm"]}px;
                padding: 6px 12px;
                font-size: {TYPOGRAPHY["size_sm"]};
                font-family: {TYPOGRAPHY["font_ui"]};
                min-width: 140px;
            }}
            QComboBox:hover {{
                border: 1px solid {COLORS["accent_primary"]};
            }}
            QComboBox::drop-down {{
                border: none;
                width: 24px;
            }}
            QComboBox::down-arrow {{
                image: none;
                border-left: 4px solid transparent;
                border-right: 4px solid transparent;
                border-top: 4px solid {COLORS["text_muted"]};
                margin-right: 8px;
            }}
            QComboBox::down-arrow:hover {{
                border-top: 4px solid {COLORS["accent_primary"]};
            }}
            QComboBox QAbstractItemView {{
                background-color: {COLORS["bg_secondary"]};
                color: {COLORS["text_primary"]};
                border: 1px solid {COLORS["border_soft"]};
                selection-background-color: {COLORS["accent_secondary"]};
                selection-color: {COLORS["accent_primary"]};
                outline: 0px;
                padding: 4px;
            }}
            """
        )

    def _create_setting_row(self, title: str, description: str, widget: QWidget) -> QWidget:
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
            f"color: {COLORS['text_primary']}; font-size: {TYPOGRAPHY['size_sm']}; font-weight: 600;"
        )
        text_layout.addWidget(lbl_title)

        lbl_desc = QLabel(description)
        lbl_desc.setWordWrap(True)
        lbl_desc.setStyleSheet(
            f"color: {COLORS['text_muted']}; font-size: {TYPOGRAPHY['size_xs']};"
        )
        text_layout.addWidget(lbl_desc)

        layout.addWidget(text_container, stretch=1)
        layout.addWidget(widget, alignment=Qt.AlignmentFlag.AlignVCenter)
        return row

    def _build_autostart_card(self) -> None:
        self._autostart_card = Card(object_name="autostartCard")
        self._left_layout.addWidget(self._autostart_card)

        title = QLabel("INICIALIZAÇÃO AUTOMÁTICA")
        title.setObjectName("sectionTitle")
        self._autostart_card.add_widget(title)

        self._autostart_switch = ToggleSwitch()
        self._autostart_switch.toggled.connect(self._on_autostart_toggled)

        row = self._create_setting_row(
            "Iniciar com o Windows",
            "Inicializa o Zerphyx silenciosamente em segundo plano na bandeja do sistema.",
            self._autostart_switch,
        )
        self._autostart_card.add_widget(row)

    def _build_global_profile_card(self) -> None:
        self._global_card = Card(object_name="globalProfileCard")
        self._left_layout.addWidget(self._global_card)

        title = QLabel("PERFIL DE OTIMIZAÇÃO GLOBAL")
        title.setObjectName("sectionTitle")
        self._global_card.add_widget(title)

        self._default_combo = QComboBox()
        self._default_combo.addItem("Standard (Seguro)", "standard")
        self._default_combo.addItem("Ultra (Agressivo)", "ultra")
        self._default_combo.addItem("Personalizado (Custom)", "custom")
        self._default_combo.currentIndexChanged.connect(self._on_default_profile_changed)

        row = self._create_setting_row(
            "Perfil Padrão do Sistema",
            "Nível de otimização padrão aplicado ao sistema e jogos sem mapeamento específico.",
            self._default_combo,
        )
        self._global_card.add_widget(row)

    def _build_custom_settings_card(self) -> None:
        self._custom_card = Card(object_name="customSettingsCard")
        self._left_layout.addWidget(self._custom_card)

        title = QLabel("AJUSTES PERSONALIZADOS (CUSTOM)")
        title.setObjectName("sectionTitle")
        self._custom_card.add_widget(title)

        self._sw_priority = ToggleSwitch()
        self._sw_priority.toggled.connect(self._save_custom_settings)
        self._custom_card.add_widget(
            self._create_setting_row(
                "Prioridade de Processo",
                "Eleva a prioridade do executável do jogo para tempo real/alta prioridade de CPU.",
                self._sw_priority,
            )
        )

        self._sw_timer = ToggleSwitch()
        self._sw_timer.toggled.connect(self._save_custom_settings)
        self._custom_card.add_widget(
            self._create_setting_row(
                "Timer de Alta Resolução",
                "Solicita resolução de clock de 0.5ms - 1.0ms para reduzir latência de input.",
                self._sw_timer,
            )
        )

        self._sw_power = ToggleSwitch()
        self._sw_power.toggled.connect(self._save_custom_settings)
        self._custom_card.add_widget(
            self._create_setting_row(
                "Plano de Energia",
                "Força a ativação do plano de energia de Desempenho Máximo/Alto Desempenho.",
                self._sw_power,
            )
        )

        self._sw_registry = ToggleSwitch()
        self._sw_registry.toggled.connect(self._save_custom_settings)
        self._custom_card.add_widget(
            self._create_setting_row(
                "Ajustes de Registro (Network/Latency)",
                "Tweaks no registro do Windows de NetworkThrottling e SystemResponsiveness.",
                self._sw_registry,
            )
        )

        # Sub-seção de serviços
        svc_container = QFrame()
        svc_container.setStyleSheet(
            f"border-top: 1px solid {COLORS['border_soft']}; margin-top: {SPACING['sm']}px; padding-top: {SPACING['sm']}px;"
        )
        svc_layout = QVBoxLayout(svc_container)
        svc_layout.setContentsMargins(0, 0, 0, 0)
        svc_layout.setSpacing(SPACING["xs"])

        svc_title = QLabel("DESATIVAÇÃO DE SERVIÇOS")
        svc_title.setStyleSheet(
            f"color: {COLORS['accent_primary']}; font-size: {TYPOGRAPHY['size_xs']}; font-weight: 700; letter-spacing: 1px;"
        )
        svc_layout.addWidget(svc_title)

        self._sw_sysmain = ToggleSwitch()
        self._sw_sysmain.toggled.connect(self._save_custom_settings)
        svc_layout.addWidget(
            self._create_setting_row(
                "Desativar SysMain (Superfetch)",
                "Reduz o uso persistente de disco/CPU em segundo plano de forma contínua.",
                self._sw_sysmain,
            )
        )

        self._sw_wsearch = ToggleSwitch()
        self._sw_wsearch.toggled.connect(self._save_custom_settings)
        svc_layout.addWidget(
            self._create_setting_row(
                "Desativar Windows Search",
                "Pausa o serviço de indexação de arquivos para prevenir stutters de CPU em jogos.",
                self._sw_wsearch,
            )
        )

        self._sw_diagtrack = ToggleSwitch()
        self._sw_diagtrack.toggled.connect(self._save_custom_settings)
        svc_layout.addWidget(
            self._create_setting_row(
                "Desativar DiagTrack (Telemetria)",
                "Interrompe o envio de telemetria diagnóstica da Microsoft durante gameplays.",
                self._sw_diagtrack,
            )
        )

        self._sw_mapsbroker = ToggleSwitch()
        self._sw_mapsbroker.toggled.connect(self._save_custom_settings)
        svc_layout.addWidget(
            self._create_setting_row(
                "Desativar MapsBroker",
                "Desliga o serviço desnecessário de gerenciamento de mapas offline.",
                self._sw_mapsbroker,
            )
        )

        self._custom_card.add_widget(svc_container)

    def _build_game_profiles_card(self) -> None:
        self._games_card = Card(object_name="gameProfilesCard")
        self._right_layout.addWidget(self._games_card)

        title = QLabel("PERFIS DE JOGOS SUPORTADOS")
        title.setObjectName("sectionTitle")
        self._games_card.add_widget(title)

        # Container para a lista de jogos
        self._games_container = QFrame()
        self._games_layout = QVBoxLayout(self._games_container)
        self._games_layout.setContentsMargins(0, 0, 0, 0)
        self._games_layout.setSpacing(SPACING["sm"])
        self._games_card.add_widget(self._games_container)

        self._game_combos: dict[str, QComboBox] = {}

        for game_name, exe_name in GAME_PROCESSES.items():
            combo = QComboBox()
            combo.addItem("Standard", "standard")
            combo.addItem("Ultra", "ultra")
            combo.addItem("Custom", "custom")
            
            # Conecta o evento passando o exe_name via closure padrão no lambda
            combo.currentIndexChanged.connect(
                lambda _, e=exe_name: self._on_game_profile_changed(e)
            )

            row = self._create_setting_row(
                game_name,
                exe_name,
                combo,
            )
            self._games_layout.addWidget(row)
            self._game_combos[exe_name.lower()] = combo

    def refresh(self) -> None:
        """Sincroniza os componentes visuais com o estado atual persistido."""
        # 1. Inicialização automática
        self._autostart_switch.blockSignals(True)
        self._autostart_switch.setChecked(self._controller.is_autostart_enabled())
        self._autostart_switch.blockSignals(False)

        # 2. Perfil Global Padrão
        default_profile = self._controller.get_default_profile()
        idx = self._default_combo.findData(default_profile)
        if idx != -1:
            self._default_combo.blockSignals(True)
            self._default_combo.setCurrentIndex(idx)
            self._default_combo.blockSignals(False)

        # 3. Ajustes Custom
        custom_settings = self._controller.get_custom_profile_settings()
        self._sw_priority.blockSignals(True)
        self._sw_priority.setChecked(custom_settings.get("process_priority", True))
        self._sw_priority.blockSignals(False)

        self._sw_timer.blockSignals(True)
        self._sw_timer.setChecked(custom_settings.get("high_resolution_timer", True))
        self._sw_timer.blockSignals(False)

        self._sw_power.blockSignals(True)
        self._sw_power.setChecked(custom_settings.get("power_plan", True))
        self._sw_power.blockSignals(False)

        self._sw_registry.blockSignals(True)
        self._sw_registry.setChecked(custom_settings.get("registry_tweaks", False))
        self._sw_registry.blockSignals(False)

        disabled_services = custom_settings.get("disable_services", [])
        self._sw_sysmain.blockSignals(True)
        self._sw_sysmain.setChecked("SysMain" in disabled_services)
        self._sw_sysmain.blockSignals(False)

        self._sw_wsearch.blockSignals(True)
        self._sw_wsearch.setChecked("WSearch" in disabled_services)
        self._sw_wsearch.blockSignals(False)

        self._sw_diagtrack.blockSignals(True)
        self._sw_diagtrack.setChecked("DiagTrack" in disabled_services)
        self._sw_diagtrack.blockSignals(False)

        self._sw_mapsbroker.blockSignals(True)
        self._sw_mapsbroker.setChecked("MapsBroker" in disabled_services)
        self._sw_mapsbroker.blockSignals(False)

        # 4. Perfis de Jogos Individuais
        for exe_name, combo in self._game_combos.items():
            profile_name = self._controller.get_game_profile(exe_name)
            idx = combo.findData(profile_name)
            if idx != -1:
                combo.blockSignals(True)
                combo.setCurrentIndex(idx)
                combo.blockSignals(False)

        self._update_custom_card_visibility()

    def _update_custom_card_visibility(self) -> None:
        """Exibe o card Custom apenas se o perfil customizado for selecionado."""
        is_custom_active = False

        # Verifica se o perfil padrão é custom
        if self._default_combo.currentData() == "custom":
            is_custom_active = True
        else:
            # Verifica se algum jogo individual está mapeado como custom
            for combo in self._game_combos.values():
                if combo.currentData() == "custom":
                    is_custom_active = True
                    break

        self._custom_card.setVisible(is_custom_active)

    @pyqtSlot(bool)
    def _on_autostart_toggled(self, checked: bool) -> None:
        self._controller.set_autostart_enabled(checked)

    @pyqtSlot(int)
    def _on_default_profile_changed(self, index: int) -> None:
        profile_name = self._default_combo.itemData(index)
        self._controller.set_default_profile(profile_name)
        self._update_custom_card_visibility()

    def _on_game_profile_changed(self, exe_name: str) -> None:
        combo = self._game_combos.get(exe_name.lower())
        if combo:
            profile_name = combo.currentData()
            self._controller.set_game_profile(exe_name, profile_name)
            self._update_custom_card_visibility()

    def _save_custom_settings(self) -> None:
        """Recupera os estados visuais dos switches custom e salva no controlador."""
        disable_services = []
        if self._sw_sysmain.isChecked():
            disable_services.append("SysMain")
        if self._sw_wsearch.isChecked():
            disable_services.append("WSearch")
        if self._sw_diagtrack.isChecked():
            disable_services.append("DiagTrack")
        if self._sw_mapsbroker.isChecked():
            disable_services.append("MapsBroker")

        settings = {
            "process_priority": self._sw_priority.isChecked(),
            "high_resolution_timer": self._sw_timer.isChecked(),
            "power_plan": self._sw_power.isChecked(),
            "disable_services": disable_services,
            "registry_tweaks": self._sw_registry.isChecked(),
        }
        self._controller.set_custom_profile_settings(settings)
        self._update_custom_card_visibility()
