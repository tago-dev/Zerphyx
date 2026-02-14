"""Zerphyx application entry point."""

import sys

from PyQt6.QtWidgets import QApplication

from ui.main_window import MainWindow
from utils.logger import get_logger


def main() -> None:
    """Initialise and run the Zerphyx application."""
    logger = get_logger()
    logger.info("Starting Zerphyx")

    app = QApplication(sys.argv)
    app.setApplicationName("Zerphyx")

    window = MainWindow()
    window.show()

    logger.info("UI initialised — ready")

    exit_code = app.exec()
    logger.info(f"Zerphyx exiting (code {exit_code})")
    sys.exit(exit_code)


if __name__ == "__main__":
    main()
