"""Politicas de decisao para o fluxo de otimizacao."""

from infrastructure.logging_and_config.settings import OptimizationResult


class OptimizationPolicyEngine:
    """Centraliza regras para avaliar aplicacao/restauracao."""

    @staticmethod
    def is_effective_optimization(result: OptimizationResult) -> bool:
        if not result.success:
            return False
        if result.action in {"power_plan_switch", "process_priority"}:
            return result.original_value != result.new_value
        if result.action in {"registry_tweak_apply", "service_profile_apply"}:
            return result.new_value != "noop"
        return False
