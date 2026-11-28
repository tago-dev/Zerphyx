//! Application layer: use cases and crash recovery. Owns transaction
//! boundaries; makes no system calls of its own.

pub mod recovery_manager;
pub mod use_cases;
