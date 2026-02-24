"""Zerphyx main application window.

The UI layer is responsible ONLY for:
  - Rendering the interface
  - Displaying metrics / status
  - Handling user interaction
  - Emitting signals to the core layer

It must NEVER contain system-level logic.
"""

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

from core.optimizer import ZerphyxOptimizer
from utils.config import APP_NAME, APP_TAGLINE, APP_VERSION, OptimizationResult


# ======================================================================
# Worker thread — keeps the UI responsive during optimization
# ======================================================================
class _OptimizationWorker(QThread):
    """Runs competitive-mode activation / deactivation off the main thread."""

    results_ready = pyqtSignal(list)
    error_occurred = pyqtSignal(str)

    def __init__(self, optimizer: ZerphyxOptimizer, *, activate: bool) -> None:
        super().__init__()
        self._optimizer = optimizer
        self._activate = activate

    def run(self) -> None:  # noqa: D401
        try:
            if self._activate:
                results = self._optimizer.activate_competitive_mode()
            else:
                results = self._optimizer.deactivate_competitive_mode()
            self.results_ready.emit(results)
        except Exception as exc:
            self.error_occurred.emit(str(exc))


# ======================================================================
# Main Window
# ======================================================================
DARK_STYLESHEET = """
    QMainWindow {
        background-color: #0a0a0a;
    }
    QWidget {
        background-color: #0a0a0a;
        color: #e0e0e0;
        font-family: 'Segoe UI', 'Inter', sans-serif;
    }

    /* ---- Header ---- */
    #title {
        font-size: 32px;
        font-weight: 700;
        color: #00e5ff;
        letter-spacing: 6px;
    }
    #version {
        font-size: 11px;
        color: #444444;
    }

    /* ---- Status ---- */
    #statusLabel {
        font-size: 13px;
        color: #777777;
        padding: 10px;
        border: 1px solid #1a1a1a;
        border-radius: 6px;
        background-color: #0f0f0f;
    }

    /* ---- Competitive Button ---- */
    #competitiveBtn {
        font-size: 15px;
        font-weight: 700;
        color: #0a0a0a;
        background-color: #00e5ff;
        border: none;
        border-radius: 8px;
        letter-spacing: 2px;
        padding: 0 20px;
    }
    #competitiveBtn:hover {
        background-color: #00b8d4;
    }
    #competitiveBtn:pressed {
        background-color: #0097a7;
    }
    #competitiveBtn:disabled {
        background-color: #1a1a1a;
        color: #444444;
    }

    /* ---- Game label ---- */
    #gameLabel {
        font-size: 12px;
        color: #555555;
        padding: 4px;
    }

    /* ---- Log ---- */
    #logTitle {
        font-size: 11px;
        font-weight: 600;
        color: #444444;
        letter-spacing: 1px;
    }
    #logArea {
        font-size: 11px;
        font-family: 'Cascadia Code', 'Consolas', monospace;
        color: #999999;
        background-color: #0f0f0f;
        border: 1px solid #1a1a1a;
        border-radius: 6px;
        padding: 10px;
    }

    /* ---- Footer ---- */
    #footer {
        font-size: 11px;
        color: #2a2a2a;
        font-style: italic;
    }
"""

# Active-state overrides applied dynamically
_STATUS_ACTIVE = "color: #00e5ff; border-color: #00e5ff;"
_STATUS_WARNING = "color: #ff9800; border-color: #ff9800;"
_STATUS_DEFAULT = "color: #777777; border-color: #1a1a1a;"

_BTN_ACTIVE = (
    "background-color: #ff1744; color: #ffffff; border: none; "
    "border-radius: 8px; font-size: 15px; font-weight: 700; "
    "letter-spacing: 2px; padding: 0 20px;"
)
_BTN_DEFAULT = ""  # reverts to stylesheet


class MainWindow(QMainWindow):
    """Zerphyx main application window."""

    def __init__(self) -> None:
        super().__init__()
        self._optimizer = ZerphyxOptimizer()
        self._worker: Optional[_OptimizationWorker] = None
        self._is_active = False
        self._last_toggle_activate: Optional[bool] = None

        self._setup_window()
        self._build_ui()
        self.setStyleSheet(DARK_STYLESHEET)
        self._check_environment()

    # ------------------------------------------------------------------
    # Window setup
    # ------------------------------------------------------------------
    def _setup_window(self) -> None:
        self.setWindowTitle(f"{APP_NAME} v{APP_VERSION}")
        self.setMinimumSize(620, 520)
        self.setFixedSize(620, 520)

    # ------------------------------------------------------------------
    # UI construction
    # ------------------------------------------------------------------
    def _build_ui(self) -> None:
        central = QWidget()
        self.setCentralWidget(central)

        root = QVBoxLayout(central)
        root.setContentsMargins(32, 28, 32, 24)
        root.setSpacing(14)

        # Header
        self._title = QLabel(APP_NAME.upper())
        self._title.setObjectName("title")
        self._title.setAlignment(Qt.AlignmentFlag.AlignCenter)
        root.addWidget(self._title)

        self._version = QLabel(f"v{APP_VERSION}")
        self._version.setObjectName("version")
        self._version.setAlignment(Qt.AlignmentFlag.AlignCenter)
        root.addWidget(self._version)

        root.addSpacing(6)

        # Status
        self._status_label = QLabel("Initializing...")
        self._status_label.setObjectName("statusLabel")
        self._status_label.setAlignment(Qt.AlignmentFlag.AlignCenter)
        root.addWidget(self._status_label)

        # Competitive mode button
        self._toggle_btn = QPushButton("ACTIVATE COMPETITIVE MODE")
        self._toggle_btn.setObjectName("competitiveBtn")
        self._toggle_btn.setFixedHeight(58)
        self._toggle_btn.setCursor(Qt.CursorShape.PointingHandCursor)
        self._toggle_btn.clicked.connect(self._on_toggle_competitive)
        root.addWidget(self._toggle_btn)

        # Game detection label
        self._game_label = QLabel("No game detected")
        self._game_label.setObjectName("gameLabel")
        self._game_label.setAlignment(Qt.AlignmentFlag.AlignCenter)
        root.addWidget(self._game_label)

        # Activity log
        log_title = QLabel("ACTIVITY LOG")
        log_title.setObjectName("logTitle")
        root.addWidget(log_title)

        self._log_area = QTextEdit()
        self._log_area.setObjectName("logArea")
        self._log_area.setReadOnly(True)
        self._log_area.setMaximumHeight(170)
        root.addWidget(self._log_area)

        # Footer
        footer = QLabel(APP_TAGLINE)
        footer.setObjectName("footer")
        footer.setAlignment(Qt.AlignmentFlag.AlignCenter)
        root.addWidget(footer)

    # ------------------------------------------------------------------
    # Initialization checks
    # ------------------------------------------------------------------
    def _check_environment(self) -> None:
        """Run initial environment validation on startup."""
        result = self._optimizer.validate_environment()

        if not result.success:
            self._set_status(f"⚠  {result.message}", warning=True)
            self._toggle_btn.setEnabled(False)
            self._log(f"WARNING: {result.message}")
        else:
            self._set_status("Ready")
            self._log("Environment validated. Ready to optimize.")
            self._refresh_game_detection()

    # ------------------------------------------------------------------
    # Game detection
    # ------------------------------------------------------------------
    def _refresh_game_detection(self) -> None:
        result = self._optimizer.detect_game()

        if result.new_value:
            self._game_label.setText(f"Detected: {result.new_value}")
            self._game_label.setStyleSheet("color: #00e5ff;")
        else:
            self._game_label.setText("No game detected")
            self._game_label.setStyleSheet("color: #555555;")

    # ------------------------------------------------------------------
    # Competitive mode toggle
    # ------------------------------------------------------------------
    @pyqtSlot()
    def _on_toggle_competitive(self) -> None:
        activate = not self._optimizer.is_competitive_mode
        self._last_toggle_activate = activate

        self._toggle_btn.setEnabled(False)
        self._set_status("Activating..." if activate else "Deactivating...")

        self._worker = _OptimizationWorker(
            self._optimizer, activate=activate
        )
        self._worker.results_ready.connect(self._on_results)
        self._worker.error_occurred.connect(self._on_error)
        self._worker.start()

    @pyqtSlot(list)
    def _on_results(self, results: List[OptimizationResult]) -> None:
        restore_summary = None
        for r in results:
            if r.action == "competitive_mode_restore_summary":
                restore_summary = r
                continue
            icon = "+" if r.success else "x"
            self._log(f"  [{icon}] {r.message}")

        if restore_summary is not None:
            icon = "+" if restore_summary.success else "!"
            self._log(f"  [{icon}] {restore_summary.message}")

        self._is_active = self._optimizer.is_competitive_mode

        if self._is_active:
            self._toggle_btn.setText("DEACTIVATE COMPETITIVE MODE")
            self._toggle_btn.setStyleSheet(_BTN_ACTIVE)
            self._set_status("COMPETITIVE MODE ACTIVE", active=True)
        else:
            self._toggle_btn.setText("ACTIVATE COMPETITIVE MODE")
            self._toggle_btn.setStyleSheet(_BTN_DEFAULT)

            if self._last_toggle_activate is False and restore_summary is not None:
                if restore_summary.new_value == "partial":
                    self._set_status("MODE OFF - RESTORE PARTIAL", warning=True)
                elif restore_summary.new_value == "failed":
                    self._set_status("MODE OFF - RESTORE FAILED", warning=True)
                elif restore_summary.new_value == "noop":
                    self._set_status("Ready (nothing to restore)")
                else:
                    self._set_status("Ready")
            elif self._last_toggle_activate is True:
                self._set_status("No optimizations applied", warning=True)
            else:
                self._set_status("Ready")

        self._toggle_btn.setEnabled(True)
        self._refresh_game_detection()

    @pyqtSlot(str)
    def _on_error(self, error: str) -> None:
        self._log(f"  [x] Error: {error}")
        self._set_status("Error occurred")
        self._toggle_btn.setEnabled(True)

    # ------------------------------------------------------------------
    # Helpers
    # ------------------------------------------------------------------
    def _log(self, message: str) -> None:
        """Append a line to the activity log widget."""
        self._log_area.append(message)

    def _set_status(
        self,
        text: str,
        *,
        active: bool = False,
        warning: bool = False,
    ) -> None:
        """Update the status label text and colour."""
        self._status_label.setText(text)
        if active:
            style = _STATUS_ACTIVE
        elif warning:
            style = _STATUS_WARNING
        else:
            style = _STATUS_DEFAULT
        self._status_label.setStyleSheet(
            f"#{self._status_label.objectName()} {{ {style} }}"
        )
