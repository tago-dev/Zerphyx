"""Portas (contratos) do dominio."""

from .admin_port import AdminPort
from .power_port import PowerPort
from .process_port import ProcessPort
from .registry_port import RegistryPort
from .service_port import ServicePort
from .timer_port import TimerPort
from .startup_port import StartupPort

__all__ = [
    "AdminPort",
    "PowerPort",
    "ProcessPort",
    "RegistryPort",
    "ServicePort",
    "TimerPort",
    "StartupPort",
]
