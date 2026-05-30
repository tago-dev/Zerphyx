"""Adapters concretos para Windows."""

from .admin_adapter import AdminAdapter
from .power_adapter import PowerAdapter
from .process_adapter import ProcessAdapter
from .process_watcher import WindowsProcessWatcher
from .registry_adapter import RegistryAdapter
from .service_adapter import ServiceAdapter
from .timer_adapter import TimerAdapter
from .startup_adapter import StartupAdapter
from .cleanup_adapter import WindowsCleanupAdapter

__all__ = [
    "AdminAdapter",
    "PowerAdapter",
    "ProcessAdapter",
    "WindowsProcessWatcher",
    "RegistryAdapter",
    "ServiceAdapter",
    "TimerAdapter",
    "StartupAdapter",
    "WindowsCleanupAdapter",
]
