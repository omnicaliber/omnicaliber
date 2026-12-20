//! Local observations of one input. Only fingerprints cross the report boundary.
use crate::{
    accounting::RequestContext,
    decision_cache::{canonical_digest, digest},
};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

/// Shared recorder for a single check. Use a separate random salt for each study.
#[derive(Clone)]
pub struct Diagnostics(Arc<Study>);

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
        Arc::ptr_eq(&self.0, &other.0)
    }
}
impl Eq for Diagnostics {}

impl Diagnostics {
    /// Identify the selected input without writing its path.
    #[must_use]
    pub fn new(salt: [u8; 32], artifact: &str) -> Self {
        Self(Arc::new(Study {
            salt,
            artifact: digest(&[artifact.as_bytes(), &salt].concat()),
            events: Mutex::default(),
        }))
    }

    fn fingerprint(&self, name: &str, value: &str) -> String {
        digest(&[name.as_bytes(), &[0], value.as_bytes(), &self.0.salt].concat())
    }

    pub(crate) fn record(&self, event: Value) {
        self.0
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

    pub(crate) fn outcome(&self, context: &RequestContext, outcome: &str) {
        self.record(json!({"kind":"lookup","id":context.request_id,"outcome":outcome}));
    }

    /// Capture observations without interpreting other runs.
    #[must_use]
    pub fn report(&self) -> Value {
        let events = self
            .0
            .events
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        json!({"version":1,"artifact":self.0.artifact,"events":*events})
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
