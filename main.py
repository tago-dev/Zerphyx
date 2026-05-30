"""Zerphyx application entry point."""

import sys

from PyQt6.QtWidgets import QApplication

from application.recovery_manager import RecoveryManager
from infrastructure.adapters.windows.admin_adapter import AdminAdapter
from infrastructure.logging_and_config.logger import get_logger
from ui.main_window import MainWindow


def main() -> None:
    """Initialise and run the Zerphyx application."""
    logger = get_logger()
    logger.info("Starting Zerphyx")

    try:
        admin = AdminAdapter()
        if not admin.is_admin():
            logger.warning("Not running as admin - requesting UAC elevation")
            admin.request_elevation()
            return

        recovery = RecoveryManager()
        for result in recovery.recover_if_needed():
            level = logger.info if result.success else logger.warning
            level(f"[recovery] {result.message}")

        app = QApplication(sys.argv)
        app.setApplicationName("Zerphyx")
        app.setQuitOnLastWindowClosed(False)

        window = MainWindow()
        if "--minimized" not in sys.argv:
            window.show()
            logger.info("UI initialised — ready")
        else:
            logger.info("UI initialised in minimized mode (system tray) — ready")

        exit_code = app.exec()
        logger.info(f"Zerphyx exiting (code {exit_code})")
        sys.exit(exit_code)
    except Exception as exc:
        logger.error(f"Fatal error during application startup: {exc}")
        sys.exit(1)


if __name__ == "__main__":
    main()
