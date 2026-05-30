"""Janela principal do Zerphyx."""

import sys
from pathlib import Path
from typing import List, Optional

from PyQt6.QtCore import Qt, QThread, pyqtSignal, pyqtSlot
from PyQt6.QtGui import QAction, QIcon, QPainter, QPixmap
from PyQt6.QtWidgets import (
    QApplication,
    QHBoxLayout,
    QLabel,
    QMainWindow,
    QMenu,
    QPushButton,
    QSizePolicy,
    QStackedWidget,
    QSystemTrayIcon,
    QVBoxLayout,
    QWidget,
)

from application.controllers import OptimizationController
from infrastructure.adapters.windows import WindowsProcessWatcher
from infrastructure.logging_and_config.settings import (
    APP_NAME,
    APP_TAGLINE,
    APP_VERSION,
    GAME_PROCESSES,
    OptimizationResult,
)
from ui.components import Card, LogViewer, PrimaryButton, StatusBadge
from ui.dashboard import DashboardWidget
from ui.limpeza_widget import LimpezaWidget
from ui.settings_widget import SettingsWidget
from ui.themes import COLORS, RADIUS, SIZES, SPACING, get_base_stylesheet

try:
    from PyQt6.QtSvg import QSvgRenderer

    _HAS_SVG = True
except ImportError:
    _HAS_SVG = False


class _OptimizationWorker(QThread):
    """Executa ativacao/desativacao fora da thread principal."""

    results_ready = pyqtSignal(list)
    error_occurred = pyqtSignal(str)

    def __init__(self, controller: OptimizationController, *, activate: bool) -> None:
        super().__init__()
        self._controller = controller
        self._activate = activate

    def run(self) -> None:
        try:
            if self._activate:
                results = self._controller.activate_competitive_mode()
            else:
                results = self._controller.deactivate_competitive_mode()
            self.results_ready.emit(results)
        except Exception as exc:  # pragma: no cover
            self.error_occurred.emit(str(exc))


class ProcessWatcherWorker(QThread):
    """Executa a escuta bloqueante do WMI em background thread."""

    game_started = pyqtSignal(str, int)
    game_stopped = pyqtSignal(str, int)
    failed = pyqtSignal(str)

    def __init__(self, game_executables: set[str]) -> None:
        super().__init__()
        self._intentional_stop = False
        self.watcher = WindowsProcessWatcher(
            game_executables=game_executables,
            on_started=self._on_started,
            on_stopped=self._on_stopped,
            on_error=self._on_error,
        )

    def _on_started(self, name: str, pid: int) -> None:
        self.game_started.emit(name, pid)

    def _on_stopped(self, name: str, pid: int) -> None:
        self.game_stopped.emit(name, pid)

    def _on_error(self, exc: Exception) -> None:
        if not self._intentional_stop:
            self.failed.emit(str(exc))

    def run(self) -> None:
        self.watcher.start_listening()

    def stop(self) -> None:
        self._intentional_stop = True
        self.watcher.stop()
        self.wait()


class MainWindow(QMainWindow):
    """Janela principal da aplicacao."""

    def __init__(self) -> None:
        super().__init__()
        self._controller = OptimizationController()
        self._worker: Optional[_OptimizationWorker] = None
        self._last_toggle_activate: Optional[bool] = None
        self._tray: Optional[QSystemTrayIcon] = None
        self._watcher_worker: Optional[ProcessWatcherWorker] = None
        self._fallback_timer = None

        self._setup_window()
        self._build_ui()
        self.setStyleSheet(get_base_stylesheet())
        self._check_environment()
        self._setup_tray()
        
        # Registra callback de encerramento limpo para threads de background
        app = QApplication.instance()
        if app:
            app.aboutToQuit.connect(self._cleanup_threads)
            
        self._start_process_watcher()

    def _setup_window(self) -> None:
        self.setWindowTitle(f"{APP_NAME} v{APP_VERSION}")
        self.setMinimumSize(SIZES["window_min_width"], SIZES["window_min_height"])
        self.resize(SIZES["window_default_width"], SIZES["window_default_height"])

        icon_path = self._asset_path("logo_zerphyx.svg")
        if icon_path.exists():
            self.setWindowIcon(QIcon(str(icon_path)))

    def _build_nav_bar(self) -> QWidget:
        bar = QWidget()
        bar.setObjectName("navBar")
        layout = QVBoxLayout(bar)
        layout.setContentsMargins(0, SPACING["md"], 0, SPACING["md"])
        layout.setSpacing(SPACING["sm"])

        # Logo at the top of the sidebar
        logo_container = QWidget()
        logo_container.setObjectName("logoContainer")
        logo_layout = QHBoxLayout(logo_container)
        logo_layout.setContentsMargins(SPACING["xl"], 0, SPACING["xl"], 0)
        
        logo = QLabel()
        logo.setObjectName("sidebarLogo")
        logo.setAlignment(Qt.AlignmentFlag.AlignLeft | Qt.AlignmentFlag.AlignVCenter)
        self._load_brand_image(logo, "logo_zerphyx_duaslinhas.png", max_width=180)
        logo_layout.addWidget(logo)
        layout.addWidget(logo_container)
        
        # Spacer below logo
        layout.addSpacing(SPACING["xs"])

        # Navigation buttons stacked vertically
        self._nav_home = QPushButton("PAINEL")
        self._nav_home.setObjectName("navBtnActive")
        self._nav_home.setCursor(Qt.CursorShape.PointingHandCursor)
        self._nav_home.clicked.connect(lambda: self._navigate(0))
        self._nav_home.setFixedHeight(48)

        self._nav_clean = QPushButton("LIMPEZA")
        self._nav_clean.setObjectName("navBtn")
        self._nav_clean.setCursor(Qt.CursorShape.PointingHandCursor)
        self._nav_clean.clicked.connect(lambda: self._navigate(1))
        self._nav_clean.setFixedHeight(48)

        self._nav_stats = QPushButton("MÉTRICAS")
        self._nav_stats.setObjectName("navBtn")
        self._nav_stats.setCursor(Qt.CursorShape.PointingHandCursor)
        self._nav_stats.clicked.connect(lambda: self._navigate(2))
        self._nav_stats.setFixedHeight(48)

        self._nav_settings = QPushButton("AJUSTES")
        self._nav_settings.setObjectName("navBtn")
        self._nav_settings.setCursor(Qt.CursorShape.PointingHandCursor)
        self._nav_settings.clicked.connect(lambda: self._navigate(3))
        self._nav_settings.setFixedHeight(48)

        layout.addWidget(self._nav_home)
        layout.addWidget(self._nav_clean)
        layout.addWidget(self._nav_stats)
        layout.addWidget(self._nav_settings)
        
        layout.addStretch(1)

        # Bottom version container
        footer_container = QWidget()
        footer_layout = QVBoxLayout(footer_container)
        footer_layout.setContentsMargins(SPACING["xl"], 0, SPACING["xl"], 0)
        footer_layout.setSpacing(SPACING["xs"])

        version_lbl = QLabel(f"v{APP_VERSION} - ALPHA")
        version_lbl.setObjectName("sidebarVersion")
        version_lbl.setAlignment(Qt.AlignmentFlag.AlignCenter)

        footer_layout.addWidget(version_lbl)
        layout.addWidget(footer_container)
        
        bar.setFixedWidth(SIZES["sidebar_width"])
        return bar

    def _build_home_page(self) -> QWidget:
        page = QWidget()
        page.setObjectName("rootContainer")

        main_layout = QHBoxLayout(page)
        main_layout.setContentsMargins(SPACING["xxl"], SPACING["xl"], SPACING["xxl"], SPACING["lg"])
        main_layout.setSpacing(SPACING["xl"])

        # LEFT COLUMN: Title, Welcome info, Optimization status badge, big trigger button
        left_widget = QWidget()
        left_layout = QVBoxLayout(left_widget)
        left_layout.setContentsMargins(0, 0, 0, 0)
        left_layout.setSpacing(SPACING["md"])

        try:
            import os
            username = os.getlogin()
        except Exception:
            username = "tago"

        welcome_title = QLabel(f"Saudações, {username}")
        welcome_title.setStyleSheet("font-size: 26px; font-weight: 700; color: #f1f5eb; background-color: transparent;")
        left_layout.addWidget(welcome_title)

        welcome_subtitle = QLabel("Visão Geral do Sistema e Métricas de Desempenho")
        welcome_subtitle.setStyleSheet("font-size: 13px; color: #b9c59a; background-color: transparent;")
        left_layout.addWidget(welcome_subtitle)

        # Large premium CTA card
        optimize_card = Card(object_name="optimizeCtaCard")
        optimize_card.setStyleSheet(f"""
            QFrame#optimizeCtaCard {{
                background-color: {COLORS["surface_card_alt"]};
                border: 1px solid {COLORS["border_accent"]};
                border-radius: {RADIUS["md"]}px;
            }}
        """)
        opt_layout = optimize_card.content_layout
        opt_layout.setContentsMargins(SPACING["lg"], SPACING["lg"], SPACING["lg"], SPACING["lg"])
        opt_layout.setSpacing(SPACING["sm"])
        
        opt_title = QLabel("Otimize seu PC")
        opt_title.setStyleSheet(f"font-size: 16px; font-weight: 700; color: {COLORS['accent_primary']}; background-color: transparent;")
        opt_layout.addWidget(opt_title)
        
        opt_desc = QLabel("Aplique ajustes de desempenho e aumente a velocidade do seu sistema instantaneamente suspendendo gargalos de segundo plano.")
        opt_desc.setWordWrap(True)
        opt_desc.setStyleSheet(f"font-size: 12px; color: {COLORS['text_secondary']}; background-color: transparent;")
        opt_layout.addWidget(opt_desc)
        left_layout.addWidget(optimize_card)

        # Status badge and button
        self._status_label = StatusBadge("INITIALIZING...")
        left_layout.addWidget(self._status_label)

        self._toggle_btn = PrimaryButton("ACTIVATE COMPETITIVE MODE")
        self._toggle_btn.setMinimumHeight(SIZES["cta_height"])
        self._toggle_btn.clicked.connect(self._on_toggle_competitive)
        left_layout.addWidget(self._toggle_btn)

        self._game_label = QLabel()
        self._game_label.setObjectName("gameLabel")
        self._game_label.setAlignment(Qt.AlignmentFlag.AlignLeft | Qt.AlignmentFlag.AlignVCenter)
        self._game_label.setVisible(False)
        left_layout.addWidget(self._game_label)

        left_layout.addStretch(1)
        main_layout.addWidget(left_widget, stretch=4)

        # RIGHT COLUMN: Activity logs taking full height
        right_widget = QWidget()
        right_layout = QVBoxLayout(right_widget)
        right_layout.setContentsMargins(0, 0, 0, 0)
        right_layout.setSpacing(SPACING["sm"])

        log_title = QLabel("Logs de Atividade:")
        log_title.setObjectName("logTitle")
        right_layout.addWidget(log_title)

        self._log_area = LogViewer()
        self._log_area.setSizePolicy(QSizePolicy.Policy.Expanding, QSizePolicy.Policy.Expanding)
        right_layout.addWidget(self._log_area)

        main_layout.addWidget(right_widget, stretch=6)

        return page

    def _build_ui(self) -> None:
        central = QWidget()
        self.setCentralWidget(central)

        outer = QHBoxLayout(central)
        outer.setContentsMargins(0, 0, 0, 0)
        outer.setSpacing(0)

        nav_bar = self._build_nav_bar()
        outer.addWidget(nav_bar)

        self._stack = QStackedWidget()
        outer.addWidget(self._stack, stretch=1)

        home_page = self._build_home_page()
        self._stack.addWidget(home_page)

        self._limpeza = LimpezaWidget(self._controller)
        self._stack.addWidget(self._limpeza)

        self._dashboard = DashboardWidget()
        self._stack.addWidget(self._dashboard)

        self._settings = SettingsWidget(self._controller)
        self._stack.addWidget(self._settings)

    def _navigate(self, index: int) -> None:
        self._stack.setCurrentIndex(index)
        
        # Reset navigation button styles
        self._nav_home.setObjectName("navBtn")
        self._nav_clean.setObjectName("navBtn")
        self._nav_stats.setObjectName("navBtn")
        self._nav_settings.setObjectName("navBtn")
        
        if index == 0:
            self._nav_home.setObjectName("navBtnActive")
        elif index == 1:
            self._nav_clean.setObjectName("navBtnActive")
        elif index == 2:
            self._nav_stats.setObjectName("navBtnActive")
            self._dashboard.refresh()
        elif index == 3:
            self._nav_settings.setObjectName("navBtnActive")
            self._settings.refresh()
            
        self._nav_home.setStyle(self._nav_home.style())
        self._nav_clean.setStyle(self._nav_clean.style())
        self._nav_stats.setStyle(self._nav_stats.style())
        self._nav_settings.setStyle(self._nav_settings.style())

    def _setup_tray(self) -> None:
        if not QSystemTrayIcon.isSystemTrayAvailable():
            return

        icon = self.windowIcon()
        if icon.isNull():
            icon = QApplication.style().standardIcon(
                QApplication.style().StandardPixmap.SP_ComputerIcon
            )

        self._tray = QSystemTrayIcon(icon, self)
        self._tray.setToolTip(f"{APP_NAME} v{APP_VERSION}")

        menu = QMenu()
        menu.setStyleSheet(
            f"""
            QMenu {{
                background-color: #0b0d11;
                color: #f1f5eb;
                border: 1px solid #1b2028;
                font-family: 'Segoe UI', sans-serif;
                font-size: 12px;
            }}
            QMenu::item:selected {{
                background-color: #2d3618;
                color: #c6ff00;
            }}
            QMenu::separator {{
                height: 1px;
                background: #1b2028;
                margin: 4px 8px;
            }}
            """
        )

        title_action = QAction(f"{APP_NAME} v{APP_VERSION}", self)
        title_action.setEnabled(False)
        menu.addAction(title_action)
        menu.addSeparator()

        self._tray_show_action = QAction("Mostrar", self)
        self._tray_show_action.triggered.connect(self._tray_toggle_window)
        menu.addAction(self._tray_show_action)

        self._tray_mode_action = QAction("Ativar Modo Competitivo", self)
        self._tray_mode_action.triggered.connect(self._on_toggle_competitive)
        menu.addAction(self._tray_mode_action)

        menu.addSeparator()

        quit_action = QAction("Sair", self)
        quit_action.triggered.connect(QApplication.quit)
        menu.addAction(quit_action)

        self._tray.setContextMenu(menu)
        self._tray.activated.connect(self._on_tray_activated)
        self._tray.show()

    def _tray_toggle_window(self) -> None:
        if self.isVisible():
            self.hide()
            if self._tray:
                self._tray_show_action.setText("Mostrar")
        else:
            self.show()
            self.raise_()
            self.activateWindow()
            if self._tray:
                self._tray_show_action.setText("Ocultar")

    @pyqtSlot(QSystemTrayIcon.ActivationReason)
    def _on_tray_activated(self, reason: QSystemTrayIcon.ActivationReason) -> None:
        if reason == QSystemTrayIcon.ActivationReason.DoubleClick:
            self._tray_toggle_window()

    def _update_tray_menu(self) -> None:
        if not self._tray:
            return
        is_active = self._controller.is_competitive_mode
        self._tray_mode_action.setText(
            "Desativar Modo Competitivo" if is_active else "Ativar Modo Competitivo"
        )
        self._tray.setToolTip(
            f"{APP_NAME} — {'MODO COMPETITIVO ATIVO' if is_active else 'Pronto'}"
        )

    def closeEvent(self, event) -> None:  # type: ignore[override]
        if self._tray and self._tray.isVisible():
            event.ignore()
            self.hide()
            self._tray_show_action.setText("Mostrar")
            self._tray.showMessage(
                APP_NAME,
                "Zerphyx continua rodando na bandeja. Clique duas vezes para abrir.",
                QSystemTrayIcon.MessageIcon.Information,
                3000,
            )
        else:
            event.accept()

    def _asset_path(self, filename: str) -> Path:
        base = Path(getattr(sys, "_MEIPASS", Path(__file__).resolve().parent.parent))
        return base / "assets" / "imagens" / filename

    def _load_brand_image(
        self, label: QLabel, filename: str, *, max_width: int
    ) -> bool:
        image_path = self._asset_path(filename)
        if not image_path.exists():
            return False

        if filename.endswith(".svg") and _HAS_SVG:
            renderer = QSvgRenderer(str(image_path))
            if renderer.isValid():
                default_size = renderer.defaultSize()
                if default_size.width() <= 0:
                    return False
                scale = max_width / default_size.width()
                target_w = max_width
                target_h = int(default_size.height() * scale)
                pixmap = QPixmap(target_w, target_h)
                pixmap.fill(Qt.GlobalColor.transparent)
                painter = QPainter(pixmap)
                renderer.render(painter)
                painter.end()
                label.setPixmap(pixmap)
                return True

        png_path = image_path.with_suffix(".png")
        for path in (image_path, png_path):
            if path.exists():
                pixmap = QPixmap(str(path))
                if not pixmap.isNull():
                    label.setPixmap(
                        pixmap.scaledToWidth(
                            max_width, Qt.TransformationMode.SmoothTransformation
                        )
                    )
        return False

    def _start_process_watcher(self) -> None:
        try:
            game_exes = set(GAME_PROCESSES.values())
            self._watcher_worker = ProcessWatcherWorker(game_exes)
            self._watcher_worker.game_started.connect(self._on_game_started)
            self._watcher_worker.game_stopped.connect(self._on_game_stopped)
            self._watcher_worker.failed.connect(self._on_watcher_failed)
            self._watcher_worker.start()
            self._log("Process watcher thread started successfully")
        except Exception as exc:
            self._on_watcher_failed(str(exc))

    def _cleanup_threads(self) -> None:
        if hasattr(self, "_watcher_worker") and self._watcher_worker:
            self._watcher_worker.stop()
            self._watcher_worker = None
        if hasattr(self, "_fallback_timer") and self._fallback_timer:
            self._fallback_timer.stop()
            self._fallback_timer = None

    @pyqtSlot(str, int)
    def _on_game_started(self, name: str, pid: int) -> None:
        game_name = self._controller._optimizer._process_service.get_game_name(name)
        self._log(f"[WMI Event] Game started: {game_name} ({name}, PID: {pid})")
        
        # Otimiza o processo se o Modo Competitivo estiver ativo
        if self._controller.is_competitive_mode:
            profile_name = self._controller.get_game_profile(name)
            self._log(f"  Modo Competitivo ativo. Otimizando {name} com perfil '{profile_name.upper()}'...")
            result = self._controller.optimize_game_process(name, pid)
            if result.success:
                self._log(f"  [+] {result.message}")
            else:
                self._log(f"  [x] {result.message}")
        
        self._refresh_game_detection()

    @pyqtSlot(str, int)
    def _on_game_stopped(self, name: str, pid: int) -> None:
        game_name = self._controller._optimizer._process_service.get_game_name(name)
        self._log(f"[WMI Event] Game stopped: {game_name} ({name}, PID: {pid})")
        
        # Limpa o PID e restaura prioridades se necessario
        result = self._controller.handle_game_stopped(name, pid)
        if result.success and pid in self._controller._optimizer._process_service.original_priorities:
            self._log(f"  [-] {result.message}")

        self._refresh_game_detection()

    @pyqtSlot(str)
    def _on_watcher_failed(self, error_msg: str) -> None:
        self._log(f"WMI event listener unavailable (Fallback active). Error: {error_msg}")
        
        # Inicia o QTimer para busca manual periodica de processos (Fallback)
        if not hasattr(self, "_fallback_timer") or not self._fallback_timer:
            from PyQt6.QtCore import QTimer
            self._fallback_timer = QTimer(self)
            self._fallback_timer.timeout.connect(self._poll_game_status)
            self._fallback_timer.start(5000) # Busca a cada 5 segundos

    def _poll_game_status(self) -> None:
        # Verifica se ha novo jogo e otimiza
        result = self._controller.check_and_optimize_running_game()
        if result:
            icon = "+" if result.success else "x"
            self._log(f"[Fallback Polling] {result.message}")
            if result.success:
                self._log(f"  [{icon}] Dynamic priority optimization applied")
        
        self._refresh_game_detection()

    def _check_environment(self) -> None:
        result = self._controller.validate_environment()
        if not result.success:
            self._set_status(f"WARNING: {result.message}", warning=True)
            self._toggle_btn.setEnabled(False)
            self._log(f"WARNING: {result.message}")
            return

        self._set_status("READY")
        self._log("Environment validated. Ready to optimize.")
        self._refresh_game_detection()

    def _refresh_game_detection(self) -> None:
        result = self._controller.detect_game()
        if result.new_value:
            self._game_label.setText(f"Detected: {result.new_value}")
            self._game_label.setStyleSheet(f"color: {COLORS['state_info']};")
            self._game_label.setVisible(True)
        else:
            self._game_label.clear()
            self._game_label.setVisible(False)

    @pyqtSlot()
    def _on_toggle_competitive(self) -> None:
        activate = not self._controller.is_competitive_mode
        self._last_toggle_activate = activate

        self._toggle_btn.setEnabled(False)
        self._set_status("ACTIVATING..." if activate else "DEACTIVATING...", info=True)

        self._worker = _OptimizationWorker(self._controller, activate=activate)
        self._worker.results_ready.connect(self._on_results)
        self._worker.error_occurred.connect(self._on_error)
        self._worker.start()

    @pyqtSlot(list)
    def _on_results(self, results: List[OptimizationResult]) -> None:
        restore_summary = None
        for result in results:
            if result.action == "competitive_mode_restore_summary":
                restore_summary = result
                continue
            icon = "+" if result.success else "x"
            self._log(f"  [{icon}] {result.message}")

        if restore_summary is not None:
            icon = "+" if restore_summary.success else "!"
            self._log(f"  [{icon}] {restore_summary.message}")

        is_active = self._controller.is_competitive_mode
        self._toggle_btn.set_active_mode(is_active)

        if is_active:
            self._toggle_btn.setText("DEACTIVATE COMPETITIVE MODE")
            self._set_status("COMPETITIVE MODE ACTIVE", active=True)
        else:
            self._toggle_btn.setText("ACTIVATE COMPETITIVE MODE")

            if self._last_toggle_activate is False and restore_summary is not None:
                if restore_summary.new_value == "partial":
                    self._set_status("MODE OFF - RESTORE PARTIAL", warning=True)
                elif restore_summary.new_value == "failed":
                    self._set_status("MODE OFF - RESTORE FAILED", warning=True)
                elif restore_summary.new_value == "noop":
                    self._set_status("READY (NOTHING TO RESTORE)")
                else:
                    self._set_status("READY")
            elif self._last_toggle_activate is True:
                self._set_status("NO OPTIMIZATIONS APPLIED", warning=True)
            else:
                self._set_status("READY")

        self._toggle_btn.setEnabled(True)
        self._refresh_game_detection()
        self._update_tray_menu()

    @pyqtSlot(str)
    def _on_error(self, error: str) -> None:
        self._log(f"  [x] Error: {error}")
        self._set_status("ERROR OCCURRED", warning=True)
        self._toggle_btn.setEnabled(True)
        self._update_tray_menu()

    def _log(self, message: str) -> None:
        self._log_area.append_entry(message)

    def _set_status(
        self,
        text: str,
        *,
        active: bool = False,
        warning: bool = False,
        info: bool = False,
    ) -> None:
        self._status_label.setText(text)
        if active:
            self._status_label.set_state("success")
        elif warning:
            self._status_label.set_state("warning")
        elif info:
            self._status_label.set_state("info")
        else:
            self._status_label.set_state("default")
