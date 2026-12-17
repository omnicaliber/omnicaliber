//! Native bindings keep source evidence in the caller and return event indices.
use super::{Check, Metric, Observation, Proposition, Subject, Trace, Violation};
use serde::{Deserialize, Serialize};

// Only an omitted bound selects the unbounded pattern.
pub(super) fn present_bound<'de, D: serde::Deserializer<'de>>(
    input: D,
) -> Result<Option<Metric>, D::Error> {
    Metric::deserialize(input).map(Some)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Batch {
    events: Vec<Event>,
    complete: bool,
    checks: Vec<Check>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Event {
    proposition: Proposition,
    subject: Option<Subject>,
    at: Option<Metric>,
}

#[derive(Serialize)]
struct ResultIndices {
    violations: Vec<Option<usize>>,
    inconclusive: Vec<Option<usize>>,
}

fn indices(items: Vec<Violation>) -> Vec<Option<usize>> {
    items
        .into_iter()
        .map(|item| item.span.map(|span| span.start))
        .collect()
}

/// Evaluate a JSON batch of checks against one ordered event list.
///
/// Each report identifies events by zero-based index. A missing occurrence
/// has no index. The caller retains the corresponding source locations.
///
/// # Errors
/// Returns an error for invalid input or a serialization failure.
pub fn evaluate_ordering(input: &str) -> serde_json::Result<String> {
    let batch: Batch = serde_json::from_str(input)?;
    let trace = Trace::ordered(
        batch
            .events
            .into_iter()
            .enumerate()
            .map(|(index, event)| Observation {
                proposition: event.proposition,
                subject: event.subject,
                span: index..index + 1,
                at: event.at,
            })
            .collect(),
    )
    .complete(batch.complete);
    let results: Vec<_> = batch
        .checks
        .iter()
        .map(|check| {
            let report = check.evaluate(&trace);
            ResultIndices {
                violations: indices(report.violations),
                inconclusive: indices(report.inconclusive),
            }
        })
        .collect();
    serde_json::to_string(&results)
}
