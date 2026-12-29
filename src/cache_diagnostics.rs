//! Local observations of a check. Fingerprint content before recording it.
use crate::{
    accounting::RequestContext,
    decision_cache::{canonical_digest, digest},
    execution::{rule_executor::Executor, run::RunPlan, run_results::RunReport},
    formats::Format,
};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

/// Shared recorder for a single check. Use a separate random salt for each study.
#[derive(Clone)]
pub struct Diagnostics {
    study: Arc<Study>,
    artifact: Option<String>,
}

struct Study {
    salt: [u8; 32],
    artifact: String,
    events: Mutex<Vec<Value>>,
}

impl std::fmt::Debug for Diagnostics {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Diagnostics")
    }
}

impl PartialEq for Diagnostics {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.study, &other.study) && self.artifact == other.artifact
    }
}
impl Eq for Diagnostics {}

impl Diagnostics {
    /// Identify the selected input without writing its path.
    #[must_use]
    pub fn new(salt: [u8; 32], artifact: &str) -> Self {
        Self {
            study: Arc::new(Study {
                salt,
                artifact: digest(&[artifact.as_bytes(), &salt].concat()),
                events: Mutex::default(),
            }),
            artifact: None,
        }
    }

    pub(crate) fn for_artifact(&self, path: &str) -> Self {
        Self {
            study: self.study.clone(),
            artifact: Some(self.fingerprint("artifact", path)),
        }
    }

    fn fingerprint(&self, name: &str, value: &str) -> String {
        digest(&[name.as_bytes(), &[0], value.as_bytes(), &self.study.salt].concat())
    }

    pub(crate) fn record(&self, mut event: Value) {
        if event["kind"] == "view" {
            event["artifact"] = json!(self.artifact.as_ref().unwrap_or(&self.study.artifact));
        }
        self.study
            .events
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(event);
    }

    pub(crate) fn view(&self, step: &str, outcome: &str, source: &[u8], settings: Value) {
        let mut inputs = json!({"source":self.fingerprint("source",&digest(source))});
        if let Value::Object(fields) = settings {
            for (name, value) in fields {
                inputs[&name] = self.fingerprint(&name, &canonical_digest(value)).into();
            }
        }
        self.record(json!({"kind":"view","step":step,"outcome":outcome,"inputs":inputs}));
    }

    pub(crate) fn decision(
        &self,
        context: &RequestContext,
        namespace: Option<&str>,
        endpoint: &str,
        body: &Value,
    ) {
        let request = body.get("request").unwrap_or(body);
        let state = &request["state"];
        let mut inputs = json!({"endpoint":self.fingerprint("endpoint",endpoint)});
        if let Some(namespace) = namespace {
            inputs["namespace"] = self.fingerprint("namespace", namespace).into();
        }
        for (name, value) in [
            ("model", &request["model"]),
            ("questions", &body["questions"]),
            ("dialect", &body["dialect"]),
            ("state", state),
            ("request", body),
        ] {
            inputs[name] = self
                .fingerprint(name, &canonical_digest(value.clone()))
                .into();
        }
        for &name in STATE_FIELDS {
            if let Some(value) = state.get(name) {
                inputs[name] = self
                    .fingerprint(name, &canonical_digest(value.clone()))
                    .into();
            }
        }
        self.record(
            json!({"kind":"decision","step":context.rule_id,"id":context.request_id,
            "artifact":self.fingerprint("artifact",&context.artifact),"inputs":inputs,
            "cache":if namespace.is_some() {"enabled"} else {"bypass"}}),
        );
    }

    pub(crate) fn answer(&self, context: &RequestContext, answer: &crate::decisions::Grounded) {
        self.record(json!({"kind":"answer","id":context.request_id,
            "result":self.fingerprint("answer",&canonical_digest(json!(answer)))}));
    }

    /// Retain the local Markdown checks until their completed results are available.
    pub fn evaluations(
        &self,
        plan: &RunPlan,
        format: Option<&str>,
    ) -> impl FnOnce(&RunReport) + use<> {
        let mut local = std::collections::BTreeMap::new();
        for input in plan.inputs() {
            if matches!(
                plan.host()
                    .configuration()
                    .format(format, input.input.path()),
                Ok(Format::Markdown)
            ) {
                let rules = input
                    .rules
                    .builtin
                    .iter()
                    .filter(|rule| {
                        matches!(rule.executor(), Executor::Prose(_) | Executor::Markdown(_))
                            && rule.derivations().is_none()
                    })
                    .map(|rule| rule.rule_id().clone())
                    .collect::<std::collections::BTreeSet<_>>();
                local.insert(input.input.key().to_owned(), rules);
            }
        }
        let trace = self.clone();
        move |run| {
            for artifact in run.artifacts() {
                let path = trace.fingerprint("artifact", artifact.path());
                let snapshot = artifact.snapshot().as_ref();
                let links = artifact.link_checks();
                for rule in artifact.selected() {
                    let policy = artifact.evaluation_identities().get(rule);
                    let mut inputs = json!({});
                    if let Some(source) = snapshot {
                        inputs["source"] = trace.fingerprint("snapshot", source.digest()).into();
                    }
                    if let Some(identity) = policy {
                        inputs["policy"] = trace.fingerprint("policy", identity).into();
                    }
                    if let Some(named) = artifact.inputs().get(rule.as_str()) {
                        inputs["named"] = trace
                            .fingerprint("named", &canonical_digest(json!(named)))
                            .into();
                    }
                    let complete = local
                        .get(artifact.path())
                        .is_some_and(|ids| ids.contains(rule))
                        && snapshot.is_some()
                        && policy.is_some()
                        && artifact.is_complete()
                        && artifact.unread().is_empty()
                        && artifact.completed().contains(rule);
                    let findings: Vec<_> = artifact
                        .findings()
                        .iter()
                        .filter(|f| &f.rule_id == rule)
                        .collect();
                    trace.record(json!({"kind":"evaluation","step":rule,"artifact":path,
                        "inputs":inputs,"complete":complete,
                        "result":trace.fingerprint("findings",&canonical_digest(json!(findings)))}));
                }
                if !links.is_empty() {
                    let queries: Vec<_> = links.iter().map(|l| (&l.lookups, l)).collect();
                    trace.record(json!({"kind":"links","artifact":path,"step":"local-links",
                        "inputs":{"queries":trace.fingerprint("links",&canonical_digest(json!(queries)))}}));
                }
            }
            for group in run.file_sets() {
                let members: Vec<_> = group
                    .sets
                    .iter()
                    .map(|(name, set)| {
                        (
                            name,
                            set.members.iter().map(|m| &m.path).collect::<Vec<_>>(),
                        )
                    })
                    .collect();
                trace.record(json!({"kind":"collection","step":group.rule,
                    "inputs":{"membership":trace.fingerprint("membership",&canonical_digest(json!(members)))},
                    "complete":group.failures.is_empty() && group.sets.values().all(|set|set.complete)}));
            }
        }
    }

    pub(crate) fn outcome(&self, context: &RequestContext, outcome: &str) {
        self.record(json!({"kind":"lookup","id":context.request_id,"outcome":outcome}));
    }

    /// Capture observations without interpreting other runs.
    #[must_use]
    pub fn report(&self) -> Value {
        let events = self
            .study
            .events
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        json!({"version":2,"artifact":self.study.artifact,"events":*events})
    }
}

const STATE_FIELDS: &[&str] = &[
    "context",
    "sentence",
    "candidate",
    "alt",
    "text",
    "content",
    "document",
    "target_only_context",
    "image",
];
