//! Compare first attempts with a shared cap before execution.
use super::{
    dollars,
    model_services::{REVIEW_LIMIT, REVIEW_MODEL},
};
use omnicaliber_core::accounting::{Entry, Report};
use serde_json::{Value, json};
use std::{collections::BTreeMap, fmt::Write};

#[derive(Default)]
pub(super) struct SuitePlan {
    pub cases: Vec<String>,
    pub workers: BTreeMap<String, usize>,
    pub rounds: Vec<(usize, bool)>,
    pub failed: bool,
}

impl SuitePlan {
    pub(super) fn write_estimates(&self, output: &mut Value, report: &Report) -> bool {
        output["cases"] = json!(self.cases);
        output["rounds"] = self.round_estimates(report);
        plan(output, report, &self.workers, self.failed)
    }

    fn round_estimates(&self, report: &Report) -> Value {
        let mut start = 0;
        let mut rows = Vec::new();
        for (index, &(end, failed)) in self.rounds.iter().enumerate() {
            let entries = &report.entries[start..end];
            let partial = failed || conditional(entries, report).1;
            let round = index + 1;
            let cost = entries
                .iter()
                .fold(0.0, |sum, entry| sum + entry.estimated_usd);
            let requests = entries.len();
            rows.push(json!({
                "round": round, "entry_start": start, "partial": partial,
                "requests": (!partial).then_some(requests),
                "estimated_usd": (!partial).then_some(cost),
                "priced_requests": requests, "priced_estimated_usd": cost
            }));
            if partial && requests == 0 {
                eprintln!("Round {round} (partial): requests and cost unknown");
            } else {
                let label = if partial { " (priced portion)" } else { "" };
                eprintln!(
                    "Round {round}{label}: {requests} requests estimated at {}",
                    dollars(cost)
                );
            }
            start = end;
        }
        Value::Array(rows)
    }
}

fn conditional(entries: &[Entry], report: &Report) -> (Vec<Value>, bool) {
    let mut stages = Vec::new();
    let prices = &report.assumptions.models;
    let mut invalid = false;
    let verifiers = entries
        .iter()
        .filter(|entry| {
            matches!(
                entry.context.rule_id.as_str(),
                "omnicaliber/fact-check" | "omnicaliber/todo-world-claim"
            )
        })
        .map(|entry| entry.verifier_model.as_ref().unwrap_or(&entry.model))
        .collect::<std::collections::BTreeSet<_>>();
    for model in verifiers {
        let rates = prices.get(model);
        invalid |= rates.is_none();
        stages.push(
            json!({"stage":"verification","when":"eligible claim passes selection",
            "model":model,"rates":rates,"problem":rates.is_none().then_some("missing price"),
            "requests":null,"estimated_usd":null}),
        );
    }
    let Some(selection) = entries
        .iter()
        .find(|e| e.context.rule_id == "document-review/selection")
    else {
        return (stages, invalid);
    };
    let generator = prices.get(REVIEW_MODEL);
    let problem = match generator {
        None => Some("missing price"),
        Some(rate) if rate.output_tokens < f64::from(REVIEW_LIMIT) => {
            Some("output_tokens below generation limit")
        }
        Some(_) if report.assumptions.budget_usd.is_none() => {
            Some("generation requires budget_usd")
        }
        _ => None,
    };
    for (stage, trigger, model) in [
        (
            "coherence",
            "selected claim with evidence",
            selection.model.as_str(),
        ),
        ("judgment", "coherent evidence", selection.model.as_str()),
        (
            "coherence-localization",
            "conflicting evidence",
            REVIEW_MODEL,
        ),
        (
            "coherence-confirmation",
            "localized conflict",
            selection.model.as_str(),
        ),
    ] {
        let mut row = json!({"stage":stage,"when":trigger,"model":model,"rates":prices.get(model),
            "requests":null,"estimated_usd":null});
        if stage == "coherence-localization" {
            row["max_tokens"] = json!(REVIEW_LIMIT);
            row["problem"] = json!(problem);
        }
        stages.push(row);
    }
    (stages, invalid || problem.is_some())
}

pub(super) fn plan(
    json: &mut Value,
    report: &Report,
    workers: &BTreeMap<String, usize>,
    failed: bool,
) -> bool {
    let cost = report.estimated_usd;
    let cap = report.assumptions.budget_usd;
    let requests = report.entries.len();
    let (stages, invalid) = conditional(&report.entries, report);
    for stage in &stages {
        let limit = stage["max_tokens"]
            .as_u64()
            .map_or_else(String::new, |n| format!(", up to {n} tokens"));
        let problem = stage["problem"]
            .as_str()
            .map_or_else(String::new, |reason| format!(", {reason}"));
        eprintln!(
            "Conditional {}: {}{limit}{problem}",
            stage["stage"], stage["model"]
        );
    }
    let partial = failed || invalid || !workers.is_empty() || !report.missing_prices.is_empty();
    let over = cap.is_some_and(|limit| cost > limit);
    let mut line = if partial && requests == 0 {
        "Partial plan: requests and cost unknown".to_owned()
    } else {
        format!(
            "{}: {requests} requests estimated at {}",
            if partial {
                "Partial plan (priced base)"
            } else {
                "Full base plan"
            },
            dollars(cost)
        )
    };
    if let Some(limit) = cap {
        let _ = write!(line, ", cap {}", dollars(limit));
        if over {
            let _ = write!(line, ", warning: {} over budget", dollars(cost - limit));
        } else if !partial {
            let _ = write!(line, ", {} headroom", dollars(limit - cost));
        }
    }
    eprintln!("{line}. Reuse, retries, conditional calls and output length can change spend.");
    json["summary"] = json!({"scope":"full_base","partial":partial,
        "estimated_usd":(!partial).then_some(cost),"priced_estimated_usd":cost,
        "estimated_requests":(!partial).then_some(requests),"priced_requests":requests,
        "budget_usd":cap,"over_budget":cap.filter(|_| over || !partial).map(|_|over),
        "overage_usd":cap.filter(|_|over).map(|limit|cost-limit),
        "headroom_usd":cap.filter(|_|!over && !partial).map(|limit|limit-cost)});
    json["conditional_stages"] = Value::Array(stages);
    for field in ["budget_skipped", "reported_usd", "accounted_usd"] {
        json[field] = Value::Null;
    }
    if partial {
        super::mark_unpriced(json, workers);
    }
    invalid
}

pub(super) fn reconcile(json: &mut Value, report: &Report) {
    let unknown = report
        .entries
        .iter()
        .filter(|e| e.reported_usd.is_none())
        .count();
    json["unknown_charges"] = json!(unknown);
    if unknown > 0 {
        json["reported_subtotal_usd"] =
            json!((unknown < report.entries.len()).then_some(report.reported_usd));
        json["reported_usd"] = Value::Null;
    }
}

pub(super) fn execution_summary(report: &Report) {
    let summary = super::cost_summary(report);
    if report.entries.iter().any(|e| e.reported_usd.is_some()) {
        eprintln!(
            "{summary}, pre-dispatch estimate {}",
            dollars(report.estimated_usd)
        );
    } else {
        eprintln!("{summary}");
    }
}
