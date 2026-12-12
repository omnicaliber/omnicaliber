//! Native checks over a complete selected record population.
use crate::{artifacts::structured::Record, rules::CheckResult};

/// Trusted native check over all selected records. The runner retains parse errors.
pub trait CollectionCheck: Send + Sync {
    /// Stable identifier for failure attribution.
    fn id(&self) -> &'static str;
    /// Evaluate the population, retaining proven findings alongside execution failures.
    /// Use `CheckResult::evaluate` for independent targets. A population-wide absence
    /// conclusion requires every relevant target to have been evaluated.
    fn check(&self, records: &[Record<'_>]) -> CheckResult;
}
