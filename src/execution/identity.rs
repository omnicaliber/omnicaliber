//! What each rule's judgments depend on, so a baseline can tell when one
//! rule's accepted findings need review without disturbing another's.
use crate::rule_id::RuleId;
use crate::rule_services::RuleService;
use crate::rules::Rule;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// Evaluation identity of each selected rule.
pub type Identities = BTreeMap<RuleId, String>;

/// Identify each rule by its ID, semantics, normalized options, and routes.
/// Runners add what else an evaluation read, such as a structured selection.
#[must_use]
pub fn evaluation_identities(rules: &[Rule]) -> Identities {
    rules
        .iter()
        .map(|rule| {
            let mut entry = json!({
                "id": rule.id(), "semantics": rule.metadata().semantics, "options": rule.options(),
            });
            if let Some(reference) = &rule.reference_identity {
                entry["reference"] = json!(reference);
            }
            // Routes change which evidence a rule sees, so they're part of its identity.
            if let Some(derivations) = rule.derivations() {
                entry["derivations"] = json!(derivations);
            }
            (rule.rule_id().clone(), digest("rule-definition-v2", &entry))
        })
        .collect()
}

/// Name a contract and hash the facts it covers. JSON objects keep sorted keys,
/// so equal facts give equal identities.
pub(crate) fn digest(contract: &str, facts: &Value) -> String {
    format!(
        "{contract}:{}",
        crate::artifacts::evidence::Snapshot::new(facts.to_string().as_bytes()).digest()
    )
}

/// Add facts that an evaluation read beyond the rule's own definition.
pub(crate) fn extend(identity: &str, facts: &Value) -> String {
    digest("rule-evaluation-v1", &json!([identity, facts]))
}

/// Identify the rules of one run, adding model settings to each rule that calls
/// a model.
pub(crate) fn run_identities(
    rules: &[Rule],
    provider: Option<&crate::decisions::OpenRouter>,
) -> Identities {
    let mut identities = evaluation_identities(rules);
    let Some(provider) = provider else {
        return identities;
    };
    for rule in rules
        .iter()
        .filter(|rule| rule.metadata().needs(RuleService::DecisionModel))
    {
        if let Some(identity) = identities.get_mut(rule.rule_id()) {
            let model = provider.identity(rule.metadata().needs(RuleService::WebSearch));
            *identity = extend(identity, &json!({"model": model}));
            #[cfg(not(target_arch = "wasm32"))]
            if rule.metadata().needs(RuleService::DocumentReview)
                && let Some(generator) = &provider.review_generator
            {
                *identity = extend(identity, &json!({"document_review": generator.config()}));
            }
        }
    }
    identities
}

/// [`run_identities`] for rules that read fields chosen by `selection`.
pub(crate) fn structured_identities(
    rules: &[Rule],
    provider: Option<&crate::decisions::OpenRouter>,
    selection: &crate::artifacts::structured::CompiledSelection,
) -> Identities {
    let selection = json!({"structured": selection.identity()});
    run_identities(rules, provider)
        .into_iter()
        .map(|(rule, identity)| (rule, extend(&identity, &selection)))
        .collect()
}
