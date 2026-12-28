//! Keep each example's decisions in a separate namespace in the working directory.
use omnicaliber_core::decision_cache::DecisionCache;
use std::time::Duration;

pub(crate) async fn open(namespace: &str) -> Result<DecisionCache, String> {
    DecisionCache::open(
        ".omnicaliber-cache/example-decisions.sqlite3",
        Duration::from_hours(720),
        namespace,
    )
    .await
}
