//! Suitability and importance are judged before any evidence search.
use super::{Evaluation, Policy, request_context};
use crate::{
    cancellation::Cancellation,
    decisions::{DecisionOutcome, OpenRouter},
    execution::claim_selection::{self, Scope},
    retrieval::Source,
};
use serde::Serialize;
use serde_json::json;

/// Model judgments for selecting a sentence, not judgments of its truth.
#[derive(Clone, Debug, Serialize)]
pub struct Selection {
    /// Model configured for these judgments.
    pub model: String,
    /// Probability the sentence is an assertion suitable for the approved-document scope.
    pub suitability: f64,
    /// Importance of the sentence's correctness to the document's reader.
    pub salience: f64,
}

pub(super) async fn select(
    target: &Source,
    policy: &Policy,
    decisions: &OpenRouter,
    cancel: &Cancellation,
    evaluation: &mut Evaluation,
) -> Result<bool, String> {
    let mut state = json!({"version": 1, "claim": evaluation.claim,
        "target_only_context": evaluation.target_context, "target_scope": target.scope});
    claim_selection::add_context(
        &mut state,
        policy.salience_context.as_deref(),
        evaluation.target_heading.as_deref(),
    );
    if state.to_string().len() > 262_144 {
        return Err("selection context exceeds 262144 bytes; nothing truncated".into());
    }
    let client = decisions.clone().with_cancellation(cancel.clone());
    let context = request_context(target, &[], "document-review/selection");
    let DecisionOutcome::Evaluated(answer) = client
        .decide_grounded(
            &context,
            state,
            &claim_selection::questions(Scope::ApprovedDocuments),
        )
        .await
        .map_err(|error| error.message)?
    else {
        evaluation.status = "planned".into();
        evaluation.reason =
            "suitability and salience require execution; retrieval not planned yet".into();
        return Ok(false);
    };
    let suitability = answer.answers["document_suitable"];
    let salience = answer.answers["salience"];
    evaluation.selection = Some(Selection {
        model: decisions.model().into(),
        suitability,
        salience,
    });
    if suitability < policy.suitability_threshold {
        evaluation.status = "unsuitable".into();
        evaluation.reason = "suitability below the configured threshold; claim not checked".into();
        return Ok(false);
    }
    if salience < policy.salience_floor {
        evaluation.status = "low_salience".into();
        evaluation.reason = "salience below the configured floor; claim not checked".into();
        return Ok(false);
    }
    Ok(true)
}
