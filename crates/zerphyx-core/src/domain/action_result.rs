//! Structured result of a single domain operation.
//!
//! Port of v1's `OptimizationResult` and the C++ `ActionResult`. Every
//! fallible operation returns one of these, and the type is `#[must_use]`:
//! with `unused_must_use = "deny"` in the workspace, dropping one on the floor
//! is a compile error.

use std::fmt;

/// Outcome of one operation, carried all the way to the UI.
#[must_use]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionResult {
    success: bool,
    action: String,
    message: String,
    original_value: Option<String>,
    new_value: Option<String>,
}

impl ActionResult {
    /// A successful result.
    pub fn ok(action: impl Into<String>, message: impl Into<String>) -> Self {
        Self::new(true, action.into(), message.into())
    }

    /// A failed result.
    pub fn fail(action: impl Into<String>, message: impl Into<String>) -> Self {
        Self::new(false, action.into(), message.into())
    }

    fn new(success: bool, action: String, message: String) -> Self {
        Self {
            success,
            action,
            message,
            original_value: None,
            new_value: None,
        }
    }

    /// Attaches the value observed before the operation.
    pub fn with_original(mut self, value: impl Into<String>) -> Self {
        self.original_value = Some(value.into());
        self
    }

    /// Attaches the value in place after the operation.
    pub fn with_new(mut self, value: impl Into<String>) -> Self {
        self.new_value = Some(value.into());
        self
    }

    #[must_use]
    pub fn success(&self) -> bool {
        self.success
    }

    #[must_use]
    pub fn action(&self) -> &str {
        &self.action
    }

    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }

    #[must_use]
    pub fn original_value(&self) -> Option<&str> {
        self.original_value.as_deref()
    }

    #[must_use]
    pub fn new_value(&self) -> Option<&str> {
        self.new_value.as_deref()
    }
}

impl fmt::Display for ActionResult {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let status = if self.success { "OK" } else { "FAIL" };
        write!(f, "[{status}] {}: {}", self.action, self.message)
    }
}
