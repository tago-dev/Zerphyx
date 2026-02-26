"""Janela principal do Zerphyx."""

from pathlib import Path
from typing import List, Optional

from PyQt6.QtCore import Qt, QThread, pyqtSignal, pyqtSlot
from PyQt6.QtGui import QIcon, QPixmap
from PyQt6.QtWidgets import QLabel, QMainWindow, QVBoxLayout, QWidget

from application.controllers import OptimizationController
from infrastructure.logging_and_config.settings import (
    APP_NAME,
    APP_TAGLINE,
    APP_VERSION,
    OptimizationResult,
)
from ui.components import Card, LogViewer, PrimaryButton, StatusBadge
from ui.themes import COLORS, SIZES, SPACING, get_base_stylesheet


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


class MainWindow(QMainWindow):
    """Janela principal da aplicacao."""

    def __init__(self) -> None:
        super().__init__()
        self._controller = OptimizationController()
        self._worker: Optional[_OptimizationWorker] = None
        self._last_toggle_activate: Optional[bool] = None

        self._setup_window()
        self._build_ui()
        self.setStyleSheet(get_base_stylesheet())
        self._check_environment()

    def _setup_window(self) -> None:
        self.setWindowTitle(f"{APP_NAME} v{APP_VERSION}")
        self.setMinimumSize(SIZES["window_min_width"], SIZES["window_min_height"])
        self.resize(SIZES["window_default_width"], SIZES["window_default_height"])

        icon_path = self._asset_path("logo_zerphyx.svg")
        if icon_path.exists():
            self.setWindowIcon(QIcon(str(icon_path)))

    def _build_ui(self) -> None:
        central = QWidget()
        central.setObjectName("rootContainer")
        self.setCentralWidget(central)

        root = QVBoxLayout(central)
        root.setContentsMargins(
            SPACING["xxl"], SPACING["xl"], SPACING["xxl"], SPACING["lg"]
        )
        root.setSpacing(SPACING["lg"])

        header_card = Card(object_name="headerCard")
        header_layout = header_card.content_layout
        header_layout.setSpacing(SPACING["sm"])

        self._logo = QLabel()
        self._logo.setAlignment(Qt.AlignmentFlag.AlignCenter)
        self._load_brand_image(
            self._logo, "logo_zerphyx.svg", max_width=SIZES["logo_max_width"]
        )
        header_layout.addWidget(self._logo)

        self._title = QLabel(APP_NAME.upper())
        self._title.setObjectName("title")
        self._title.setAlignment(Qt.AlignmentFlag.AlignCenter)
        header_layout.addWidget(self._title)

        self._version = QLabel(f"v{APP_VERSION} - ALPHA TEST")
        self._version.setObjectName("version")
        self._version.setAlignment(Qt.AlignmentFlag.AlignCenter)
        header_layout.addWidget(self._version)

        self._slogan = QLabel(APP_TAGLINE.upper())
        self._slogan.setObjectName("slogan")
        self._slogan.setAlignment(Qt.AlignmentFlag.AlignCenter)
        if self._load_brand_image(
            self._slogan, "slogan.svg", max_width=SIZES["slogan_max_width"]
        ):
            self._slogan.setObjectName("sloganImage")
        header_layout.addWidget(self._slogan)

        root.addWidget(header_card)

        self._status_label = StatusBadge("INITIALIZING...")
        root.addWidget(self._status_label)

        self._toggle_btn = PrimaryButton("ACTIVATE COMPETITIVE MODE")
        self._toggle_btn.setMinimumHeight(SIZES["cta_height"])
        self._toggle_btn.clicked.connect(self._on_toggle_competitive)
        root.addWidget(self._toggle_btn)

        self._game_label = QLabel("No game detected")
        self._game_label.setObjectName("gameLabel")
        self._game_label.setAlignment(Qt.AlignmentFlag.AlignCenter)
        root.addWidget(self._game_label)

        log_title = QLabel("ACTIVITY LOGS")
        log_title.setObjectName("logTitle")
        root.addWidget(log_title)

        self._log_area = LogViewer()
        self._log_area.setMinimumHeight(SIZES["log_min_height"])
        root.addWidget(self._log_area)

        footer = QLabel(APP_TAGLINE)
        footer.setObjectName("footer")
        footer.setAlignment(Qt.AlignmentFlag.AlignCenter)
        root.addWidget(footer)

    def _asset_path(self, filename: str) -> Path:
        return Path(__file__).resolve().parent.parent / "assets" / "imagens" / filename

    def _load_brand_image(self, label: QLabel, filename: str, *, max_width: int) -> bool:
        image_path = self._asset_path(filename)
        if not image_path.exists():
            return False
        pixmap = QPixmap(str(image_path))
        if pixmap.isNull():
            return False
        label.setPixmap(
            pixmap.scaledToWidth(max_width, Qt.TransformationMode.SmoothTransformation)
        )
        return True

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
        else:
            self._game_label.setText("No game detected")
            self._game_label.setStyleSheet(f"color: {COLORS['text_muted']};")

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
            self._set_status("READY")

        self._toggle_btn.setEnabled(True)
        self._refresh_game_detection()

    @pyqtSlot(str)
    def _on_error(self, error: str) -> None:
        self._log(f"  [x] Error: {error}")
        self._set_status("ERROR OCCURRED", warning=True)
        self._toggle_btn.setEnabled(True)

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
"""Janela principal do Zerphyx."""

from pathlib import Path
from typing import List, Optional

from PyQt6.QtCore import Qt, QThread, pyqtSignal, pyqtSlot
from PyQt6.QtGui import QIcon, QPixmap
from PyQt6.QtWidgets import QLabel, QMainWindow, QVBoxLayout, QWidget

from application.controllers import OptimizationController
from infrastructure.logging_and_config.settings import (
    APP_NAME,
    APP_TAGLINE,
    APP_VERSION,
    OptimizationResult,
)
from ui.components import Card, LogViewer, PrimaryButton, StatusBadge
from ui.themes import COLORS, SIZES, SPACING, get_base_stylesheet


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
        except Exception as exc:  # pragma: no cover - protecao de thread UI
            self.error_occurred.emit(str(exc))


class MainWindow(QMainWindow):
    """Janela principal da aplicacao."""

    def __init__(self) -> None:
        super().__init__()
        self._controller = OptimizationController()
        self._worker: Optional[_OptimizationWorker] = None
        self._last_toggle_activate: Optional[bool] = None

        self._setup_window()
        self._build_ui()
        self.setStyleSheet(get_base_stylesheet())
        self._check_environment()

    def _setup_window(self) -> None:
        self.setWindowTitle(f"{APP_NAME} v{APP_VERSION}")
        self.setMinimumSize(SIZES["window_min_width"], SIZES["window_min_height"])
        self.resize(SIZES["window_default_width"], SIZES["window_default_height"])

        icon_path = self._asset_path("logo_zerphyx.svg")
        if icon_path.exists():
            self.setWindowIcon(QIcon(str(icon_path)))

    def _build_ui(self) -> None:
        central = QWidget()
        central.setObjectName("rootContainer")
        self.setCentralWidget(central)

        root = QVBoxLayout(central)
        root.setContentsMargins(
            SPACING["xxl"], SPACING["xl"], SPACING["xxl"], SPACING["lg"]
        )
        root.setSpacing(SPACING["lg"])

        header_card = Card(object_name="headerCard")
        header_layout = header_card.content_layout
        header_layout.setSpacing(SPACING["sm"])

        self._logo = QLabel()
        self._logo.setAlignment(Qt.AlignmentFlag.AlignCenter)
        self._load_brand_image(
            self._logo, "logo_zerphyx.svg", max_width=SIZES["logo_max_width"]
        )
        header_layout.addWidget(self._logo)

        self._title = QLabel(APP_NAME.upper())
        self._title.setObjectName("title")
        self._title.setAlignment(Qt.AlignmentFlag.AlignCenter)
        header_layout.addWidget(self._title)

        self._version = QLabel(f"v{APP_VERSION} - ALPHA TEST")
        self._version.setObjectName("version")
        self._version.setAlignment(Qt.AlignmentFlag.AlignCenter)
        header_layout.addWidget(self._version)

        self._slogan = QLabel(APP_TAGLINE.upper())
        self._slogan.setObjectName("slogan")
        self._slogan.setAlignment(Qt.AlignmentFlag.AlignCenter)
        if self._load_brand_image(
            self._slogan, "slogan.svg", max_width=SIZES["slogan_max_width"]
        ):
            self._slogan.setObjectName("sloganImage")
        header_layout.addWidget(self._slogan)

        root.addWidget(header_card)

        self._status_label = StatusBadge("INITIALIZING...")
        root.addWidget(self._status_label)

        self._toggle_btn = PrimaryButton("ACTIVATE COMPETITIVE MODE")
        self._toggle_btn.setMinimumHeight(SIZES["cta_height"])
        self._toggle_btn.clicked.connect(self._on_toggle_competitive)
        root.addWidget(self._toggle_btn)

        self._game_label = QLabel("No game detected")
        self._game_label.setObjectName("gameLabel")
        self._game_label.setAlignment(Qt.AlignmentFlag.AlignCenter)
        root.addWidget(self._game_label)

        log_title = QLabel("ACTIVITY LOGS")
        log_title.setObjectName("logTitle")
        root.addWidget(log_title)

        self._log_area = LogViewer()
        self._log_area.setMinimumHeight(SIZES["log_min_height"])
        root.addWidget(self._log_area)

        footer = QLabel(APP_TAGLINE)
        footer.setObjectName("footer")
        footer.setAlignment(Qt.AlignmentFlag.AlignCenter)
        root.addWidget(footer)

    def _asset_path(self, filename: str) -> Path:
        return Path(__file__).resolve().parent.parent / "assets" / "imagens" / filename

    def _load_brand_image(self, label: QLabel, filename: str, *, max_width: int) -> bool:
        image_path = self._asset_path(filename)
        if not image_path.exists():
            return False
        pixmap = QPixmap(str(image_path))
        if pixmap.isNull():
            return False
        label.setPixmap(
            pixmap.scaledToWidth(max_width, Qt.TransformationMode.SmoothTransformation)
        )
        return True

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
        else:
            self._game_label.setText("No game detected")
            self._game_label.setStyleSheet(f"color: {COLORS['text_muted']};")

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

    @pyqtSlot(str)
    def _on_error(self, error: str) -> None:
        self._log(f"  [x] Error: {error}")
        self._set_status("ERROR OCCURRED", warning=True)
        self._toggle_btn.setEnabled(True)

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
"""Janela principal do Zerphyx."""

from pathlib import Path
from typing import List, Optional

from PyQt6.QtCore import Qt, QThread, pyqtSignal, pyqtSlot
from PyQt6.QtGui import QIcon, QPixmap
from PyQt6.QtWidgets import QLabel, QMainWindow, QVBoxLayout, QWidget

from application.controllers import OptimizationController
from infrastructure.logging_and_config.settings import (
    APP_NAME,
    APP_TAGLINE,
    APP_VERSION,
    OptimizationResult,
)
from ui.components import Card, LogViewer, PrimaryButton, StatusBadge
from ui.themes import COLORS, SIZES, SPACING, get_base_stylesheet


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
        except Exception as exc:  # pragma: no cover - protecao de thread UI
            self.error_occurred.emit(str(exc))


class MainWindow(QMainWindow):
    """Janela principal da aplicacao."""

    def __init__(self) -> None:
        super().__init__()
        self._controller = OptimizationController()
        self._worker: Optional[_OptimizationWorker] = None
        self._last_toggle_activate: Optional[bool] = None

        self._setup_window()
        self._build_ui()
        self.setStyleSheet(get_base_stylesheet())
        self._check_environment()

    def _setup_window(self) -> None:
        self.setWindowTitle(f"{APP_NAME} v{APP_VERSION}")
        self.setMinimumSize(SIZES["window_min_width"], SIZES["window_min_height"])
        self.resize(SIZES["window_default_width"], SIZES["window_default_height"])

        icon_path = self._asset_path("logo_zerphyx.svg")
        if icon_path.exists():
            self.setWindowIcon(QIcon(str(icon_path)))

    def _build_ui(self) -> None:
        central = QWidget()
        central.setObjectName("rootContainer")
        self.setCentralWidget(central)

        root = QVBoxLayout(central)
        root.setContentsMargins(
            SPACING["xxl"], SPACING["xl"], SPACING["xxl"], SPACING["lg"]
        )
        root.setSpacing(SPACING["lg"])

        header_card = Card(object_name="headerCard")
        header_layout = header_card.content_layout
        header_layout.setSpacing(SPACING["sm"])

        self._logo = QLabel()
        self._logo.setAlignment(Qt.AlignmentFlag.AlignCenter)
        self._load_brand_image(
            self._logo, "logo_zerphyx.svg", max_width=SIZES["logo_max_width"]
        )
        header_layout.addWidget(self._logo)

        self._title = QLabel(APP_NAME.upper())
        self._title.setObjectName("title")
        self._title.setAlignment(Qt.AlignmentFlag.AlignCenter)
        header_layout.addWidget(self._title)

        self._version = QLabel(f"v{APP_VERSION} - ALPHA TEST")
        self._version.setObjectName("version")
        self._version.setAlignment(Qt.AlignmentFlag.AlignCenter)
        header_layout.addWidget(self._version)

        self._slogan = QLabel(APP_TAGLINE.upper())
        self._slogan.setObjectName("slogan")
        self._slogan.setAlignment(Qt.AlignmentFlag.AlignCenter)
        if self._load_brand_image(
            self._slogan, "slogan.svg", max_width=SIZES["slogan_max_width"]
        ):
            self._slogan.setObjectName("sloganImage")
        header_layout.addWidget(self._slogan)

        root.addWidget(header_card)

        self._status_label = StatusBadge("INITIALIZING...")
        root.addWidget(self._status_label)

        self._toggle_btn = PrimaryButton("ACTIVATE COMPETITIVE MODE")
        self._toggle_btn.setMinimumHeight(SIZES["cta_height"])
        self._toggle_btn.clicked.connect(self._on_toggle_competitive)
        root.addWidget(self._toggle_btn)

        self._game_label = QLabel("No game detected")
        self._game_label.setObjectName("gameLabel")
        self._game_label.setAlignment(Qt.AlignmentFlag.AlignCenter)
        root.addWidget(self._game_label)

        log_title = QLabel("ACTIVITY LOGS")
        log_title.setObjectName("logTitle")
        root.addWidget(log_title)

        self._log_area = LogViewer()
        self._log_area.setMinimumHeight(SIZES["log_min_height"])
        root.addWidget(self._log_area)

        footer = QLabel(APP_TAGLINE)
        footer.setObjectName("footer")
        footer.setAlignment(Qt.AlignmentFlag.AlignCenter)
        root.addWidget(footer)

    def _asset_path(self, filename: str) -> Path:
        return Path(__file__).resolve().parent.parent / "assets" / "imagens" / filename

    def _load_brand_image(self, label: QLabel, filename: str, *, max_width: int) -> bool:
        image_path = self._asset_path(filename)
        if not image_path.exists():
            return False
        pixmap = QPixmap(str(image_path))
        if pixmap.isNull():
            return False
        label.setPixmap(
            pixmap.scaledToWidth(max_width, Qt.TransformationMode.SmoothTransformation)
        )
        return True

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
        else:
            self._game_label.setText("No game detected")
            self._game_label.setStyleSheet(f"color: {COLORS['text_muted']};")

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

    @pyqtSlot(str)
    def _on_error(self, error: str) -> None:
        self._log(f"  [x] Error: {error}")
        self._set_status("ERROR OCCURRED", warning=True)
        self._toggle_btn.setEnabled(True)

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
"""Janela principal do Zerphyx."""

from typing import List, Optional

from PyQt6.QtCore import Qt, QThread, pyqtSignal, pyqtSlot
from PyQt6.QtWidgets import (
    QLabel,
    QMainWindow,
    QPushButton,
    QTextEdit,
    QVBoxLayout,
    QWidget,
)

from application.controllers import OptimizationController
from infrastructure.logging_and_config.settings import (
    APP_NAME,
    APP_TAGLINE,
    APP_VERSION,
    OptimizationResult,
)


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
        except Exception as exc:
            self.error_occurred.emit(str(exc))


class MainWindow(QMainWindow):
    """Janela principal da aplicacao."""

    def __init__(self) -> None:
        super().__init__()
        self._controller = OptimizationController()
        self._worker: Optional[_OptimizationWorker] = None
        self._last_toggle_activate: Optional[bool] = None

        self._setup_window()
        self._build_ui()
        self.setStyleSheet(get_base_stylesheet())
        self._check_environment()

    def _setup_window(self) -> None:
        self.setWindowTitle(f"{APP_NAME} v{APP_VERSION}")
        self.setMinimumSize(SIZES["window_min_width"], SIZES["window_min_height"])
        self.resize(SIZES["window_default_width"], SIZES["window_default_height"])

        icon_path = self._asset_path("logo_zerphyx.svg")
        if icon_path.exists():
            self.setWindowIcon(QIcon(str(icon_path)))

    def _build_ui(self) -> None:
        central = QWidget()
        central.setObjectName("rootContainer")
        self.setCentralWidget(central)

        root = QVBoxLayout(central)
        root.setContentsMargins(
            SPACING["xl"], SPACING["lg"], SPACING["xl"], SPACING["md"]
        )
        root.setSpacing(SPACING["md"])

        header_card = Card(object_name="headerCard")
        header_layout = header_card.content_layout
        header_layout.setSpacing(SPACING["xs"])

        self._logo = QLabel()
        self._logo.setAlignment(Qt.AlignmentFlag.AlignCenter)
        self._load_brand_image(
            self._logo, "logo_zerphyx.svg", max_width=SIZES["logo_max_width"]
        )
        header_layout.addWidget(self._logo)

        self._slogan = QLabel(APP_TAGLINE.upper())
        self._slogan.setObjectName("slogan")
        self._slogan.setAlignment(Qt.AlignmentFlag.AlignCenter)
        if self._load_brand_image(
            self._slogan, "slogan.svg", max_width=SIZES["slogan_max_width"]
        ):
            self._slogan.setObjectName("sloganImage")
        header_layout.addWidget(self._slogan)

        root.addWidget(header_card)
        root.addSpacing(SPACING["sm"])

        self._status_label = StatusBadge("INITIALIZING...")
        root.addWidget(self._status_label)

        self._toggle_btn = PrimaryButton("ACTIVATE COMPETITIVE MODE")
        self._toggle_btn.setMinimumHeight(SIZES["cta_height"])
        self._toggle_btn.clicked.connect(self._on_toggle_competitive)
        root.addWidget(self._toggle_btn)

        self._game_label = QLabel("No game detected")
        self._game_label.setObjectName("gameLabel")
        self._game_label.setAlignment(Qt.AlignmentFlag.AlignCenter)
        self._game_label.setVisible(False)
        root.addWidget(self._game_label)

        log_title = QLabel("Activity Logs:")
        log_title.setObjectName("logTitle")
        root.addWidget(log_title)

        self._log_area = LogViewer()
        self._log_area.setMinimumHeight(SIZES["log_min_height"])
        root.addWidget(self._log_area)

        root.addStretch(1)

        footer = QLabel(f"v{APP_VERSION} - ALPHA TEST")
        footer.setObjectName("footer")
        footer.setAlignment(Qt.AlignmentFlag.AlignCenter)
        root.addWidget(footer)

    def _asset_path(self, filename: str) -> Path:
        return Path(__file__).resolve().parent.parent / "assets" / "imagens" / filename

    def _load_brand_image(self, label: QLabel, filename: str, *, max_width: int) -> bool:
        image_path = self._asset_path(filename)
        if not image_path.exists():
            return False
        pixmap = QPixmap(str(image_path))
        if pixmap.isNull():
            return False
        label.setPixmap(
            pixmap.scaledToWidth(max_width, Qt.TransformationMode.SmoothTransformation)
        )
        return True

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

    @pyqtSlot(str)
    def _on_error(self, error: str) -> None:
        self._log(f"  [x] Error: {error}")
        self._set_status("ERROR OCCURRED", warning=True)
        self._toggle_btn.setEnabled(True)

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
