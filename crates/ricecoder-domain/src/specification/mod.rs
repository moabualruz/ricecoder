//! Specification Aggregate Root
//!
//! Specification aggregate with full DDD compliance
//! - Aggregate root with encapsulated Requirement and Task entities
//! - Invariant enforcement (requirements have AC, tasks trace to requirements)
//! - Domain event emission for all state changes
//! - Immutable identity
//! - Completion percentage calculation

mod aggregate;
mod requirement;
mod task;
#[cfg(test)]
mod tests;

pub use aggregate::{SpecStatus, Specification};
pub use requirement::Requirement;
pub use task::{Task, TaskStatus};
