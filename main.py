"""Zerphyx application entry point."""

import sys

from PyQt6.QtWidgets import QApplication

from application.recovery_manager import RecoveryManager
from infrastructure.logging_and_config.logger import get_logger
from ui.main_window import MainWindow


def main() -> None:
    """Initialise and run the Zerphyx application."""
    logger = get_logger()
    logger.info("Starting Zerphyx")
    recovery = RecoveryManager()
    for result in recovery.recover_if_needed():
        level = logger.info if result.success else logger.warning
        level(f"[recovery] {result.message}")

    app = QApplication(sys.argv)
    app.setApplicationName("Zerphyx")
    app.setQuitOnLastWindowClosed(False)

    window = MainWindow()
    window.show()

    logger.info("UI initialised — ready")

    exit_code = app.exec()
    logger.info(f"Zerphyx exiting (code {exit_code})")
    sys.exit(exit_code)


if __name__ == "__main__":
    main()
