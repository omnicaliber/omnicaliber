//! Suppression interpretation and cross-run matching, separate from reporting.
pub mod baseline;
pub mod finalization;
pub mod policy;
pub mod revisions;
pub mod suppressions;
pub mod unused_suppression;

pub use finalization::{FinalizedFindings, FindingDecision, FindingMode, Presentation};
pub use policy::{Disposition, FindingPolicy};

mod run_gate;
pub(crate) use run_gate::run_gate;
