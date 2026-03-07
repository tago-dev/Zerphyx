"""Testes para OptimizationResult."""

from infrastructure.logging_and_config.settings import OptimizationResult


class TestOptimizationResult:
    def test_str_success(self):
        r = OptimizationResult(success=True, action="foo", message="bar")
        assert str(r) == "[OK] foo: bar"

    def test_str_failure(self):
        r = OptimizationResult(success=False, action="foo", message="bar")
        assert str(r) == "[FAIL] foo: bar"

    def test_defaults_are_none(self):
        r = OptimizationResult(success=True, action="x", message="y")
        assert r.original_value is None
        assert r.new_value is None

    def test_stores_values(self):
        r = OptimizationResult(
            success=True, action="x", message="y",
            original_value=1, new_value=2,
        )
        assert r.original_value == 1
        assert r.new_value == 2

    def test_equality(self):
        r1 = OptimizationResult(success=True, action="a", message="b")
        r2 = OptimizationResult(success=True, action="a", message="b")
        assert r1 == r2
