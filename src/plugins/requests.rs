//! Typed outgoing requests; negotiated versions are stamped before serialization.
use super::protocol;
use serde::Serialize;
use serde_json::Value;
use std::num::NonZeroU64;

/// Holds the place of a request's number, which its process assigns.
pub(super) const UNNUMBERED: NonZeroU64 = NonZeroU64::MIN;

pub(super) trait HostRequest: Serialize {
    fn stamp_protocol(&mut self, protocol: i64);
    fn number(&mut self, number: NonZeroU64);
    /// Leave out the first `count` exports, which have answered.
    fn answered(&mut self, count: usize);
}

/// A request for one export.
#[cfg_attr(target_arch = "wasm32", allow(dead_code, reason = "no plugin runs"))]
pub(super) trait ExportRequest: HostRequest {
    /// Whether the answer carries facts, which limits its size.
    const FACTS: bool = false;
    /// Whether the request itself carries facts. One that carries a file's text has the
    /// file's own limit.
    const SENDS_FACTS: bool = false;
    /// Whether a rule may ask for decisions before it answers.
    const DECIDES: bool = false;
    fn export(&self) -> &str;
}

macro_rules! host_requests {
    ($($request:ident $([$($name:ident),+])?),+ $(,)?) => {$ (
        impl HostRequest for protocol::$request {
            fn stamp_protocol(&mut self, protocol: i64) {
                self.protocol = protocol;
            }
            fn number(&mut self, number: NonZeroU64) {
                self.request = number;
            }
            fn answered(&mut self, _count: usize) {}
        }
        impl ExportRequest for protocol::$request {
            $($(const $name: bool = true;)+)?
            fn export(&self) -> &str {
                &self.export
            }
        }
    )+};
}
host_requests!(
    AdaptRequest,
    EnumerateRequest[FACTS, SENDS_FACTS],
    FetchRequest[FACTS, SENDS_FACTS],
    ReportRequest,
    InputCheckRequest[FACTS, SENDS_FACTS, DECIDES],
    InputPlanRequest[FACTS, SENDS_FACTS],
    CollectRequest[FACTS],
    CompareRequest[FACTS, SENDS_FACTS],
    ExtractCommentsRequest[FACTS, SENDS_FACTS],
    ExtractDeclarationsRequest[FACTS, SENDS_FACTS],
    ExtractDependenciesRequest,
    ExtractCodeDiagnosticsRequest
);

impl HostRequest for protocol::CheckRequest {
    fn stamp_protocol(&mut self, protocol: i64) {
        self.protocol = protocol;
    }
    fn number(&mut self, number: NonZeroU64) {
        self.request = number;
    }
    fn answered(&mut self, count: usize) {
        self.checks.drain(..count.min(self.checks.len()));
    }
}

/// Give a request the protocol that loading negotiated with its worker.
pub(super) fn stamp(request: &mut impl HostRequest, negotiated: u32) -> Result<(), String> {
    if !super::manifests::SUPPORTED_PROTOCOLS.contains(&negotiated) {
        return Err(format!("unsupported worker protocol {negotiated}"));
    }
    request.stamp_protocol(negotiated.into());
    Ok(())
}

pub(super) fn object(value: &Value) -> Result<protocol::RecordUnknown, String> {
    value
        .as_object()
        .cloned()
        .map(protocol::RecordUnknown)
        .ok_or_else(|| "worker options and report content must be objects".into())
}

impl From<&crate::artifacts::evidence::Snapshot> for protocol::Snapshot {
    fn from(snapshot: &crate::artifacts::evidence::Snapshot) -> Self {
        Self {
            digest: snapshot.digest().into(),
            byte_length: snapshot.byte_length() as u64,
        }
    }
}

// Preserve the existing digest input: planning includes the negotiated version,
// whereas extractor identities predate protocol stamping at the transport boundary.
pub(super) fn identity(request: &impl Serialize, include_protocol: bool) -> Result<String, String> {
    let mut value = serde_json::to_value(request).map_err(|error| error.to_string())?;
    let fields = value.as_object_mut().ok_or("request must be an object")?;
    fields.remove("request_identity");
    fields.remove("request");
    if !include_protocol {
        fields.remove("protocol");
    }
    super::planning::digest(&value)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "test fixtures")]
    use super::*;
    use protocol::*;
    use serde_json::json;

    fn check(mut request: impl HostRequest, schema_name: &str, operation: &str) -> Value {
        assert!(stamp(&mut request, 99).unwrap_err().contains("unsupported"));
        stamp(&mut request, 2).unwrap();
        let wire = serde_json::to_value(request).unwrap();
        let mut schema: Value = serde_json::from_str(include_str!(
            "../../schemas/worker-protocol/worker-protocol-v2.json"
        ))
        .unwrap();
        schema["$ref"] = json!(format!("#/$defs/{schema_name}"));
        jsonschema::validator_for(&schema)
            .unwrap()
            .validate(&wire)
            .unwrap();
        assert_eq!(wire["protocol"], 2);
        assert_eq!(wire["operation"], operation);
        let options = if operation == "check" {
            &wire["checks"][0]["options"]
        } else {
            &wire["options"]
        };
        assert_eq!(options, &json!({"custom": [null, {"nested": true}, 42]}));
        wire
    }

    #[test]
    fn source_requests_preserve_wire_contract() {
        let options = object(&json!({"custom": [null, {"nested": true}, 42]})).unwrap();
        let export = "example".to_owned();
        check(
            EnumerateRequest {
                export: export.clone(),
                operation: EnumerateRequestOperation::Enumerate,
                options: options.clone(),
                protocol: 99,
                request: UNNUMBERED,
                url: "https://example.org/tickets".into(),
            },
            "EnumerateRequest",
            "enumerate",
        );
        check(
            FetchRequest {
                export,
                operation: FetchRequestOperation::Fetch,
                options,
                protocol: 99,
                request: UNNUMBERED,
                url: "https://example.org/tickets/42".into(),
            },
            "FetchRequest",
            "fetch",
        );
    }

    #[test]
    fn generated_requests_preserve_wire_contract_and_open_content() {
        let options = object(&json!({"custom": [null, {"nested": true}, 42]})).unwrap();
        let snapshot: Snapshot = (&crate::artifacts::evidence::Snapshot::new(b"hello")).into();
        let export = "example".to_owned();
        let source = "hello".to_owned();
        check(
            AdaptRequest {
                export: export.clone(),
                operation: AdaptRequestOperation::Adapt,
                options: options.clone(),
                protocol: 99,
                request: UNNUMBERED,
                snapshot: snapshot.clone(),
                source: source.clone(),
            },
            "AdaptRequest",
            "adapt",
        );
        check(
            CheckRequest {
                markdown_tree: vec![MarkdownNode {
                    definition_span: None,
                    destination: None,
                    link_kind: None,
                    kind: MarkdownNodeKind::Document,
                    span: Span { start: 0, end: 5 },
                    parent: None,
                    level: None,
                }],
                comment_spans: None,
                cache_enabled: None,
                cache_reply: None,
                checks: vec![RuleCheck {
                    export: export.clone(),
                    options: options.clone(),
                }],
                operation: CheckRequestOperation::Check,
                path: Some("input.md".into()),
                root: "/project".into(),
                source: Some(source.clone()),
                protocol: 99,
                request: UNNUMBERED,
                snapshot: snapshot.clone(),
                prose: Some(Prose {
                    text: source.clone(),
                    words: 1,
                }),
                data: None,
                front_matter: Some(FrontMatter {
                    fields: None,
                    locations: Vec::new(),
                }),
            },
            "CheckRequest",
            "check",
        );
        let report =
            json!({"findings": [{"extra": [false, null]}], "uncertainty": {"reason": "missing"}});
        let wire = check(
            ReportRequest {
                export: export.clone(),
                operation: ReportRequestOperation::Report,
                options: options.clone(),
                protocol: 99,
                request: UNNUMBERED,
                report: object(&report).unwrap(),
            },
            "ReportRequest",
            "report",
        );
        assert_eq!(wire["report"], report);
        check(
            ExtractCommentsRequest {
                export: export.clone(),
                operation: ExtractCommentsRequestOperation::ExtractComments1,
                options: options.clone(),
                protocol: 99,
                request: UNNUMBERED,
                snapshot: snapshot.clone(),
                source: source.clone(),
            },
            "ExtractCommentsRequest",
            "extract-comments@1",
        );
        check(
            ExtractDeclarationsRequest {
                export: export.clone(),
                operation: ExtractDeclarationsRequestOperation::ExtractDeclarations1,
                options: options.clone(),
                protocol: 99,
                request: UNNUMBERED,
                snapshot: snapshot.clone(),
                source: source.clone(),
            },
            "ExtractDeclarationsRequest",
            "extract-declarations@1",
        );
    }

    #[test]
    fn extractor_requests_preserve_wire_contract_and_identity() {
        let options = object(&json!({"custom": [null, {"nested": true}, 42]})).unwrap();
        let snapshot: Snapshot = (&crate::artifacts::evidence::Snapshot::new(b"hello")).into();
        let export = "example".to_owned();
        let source = "hello".to_owned();
        let files = RecordDependencySource(
            [(
                "main.rs".into(),
                DependencySource {
                    source,
                    snapshot: snapshot.clone(),
                },
            )]
            .into(),
        );
        let mut dependencies = ExtractDependenciesRequest {
            export: export.clone(),
            operation: ExtractDependenciesRequestOperation::ExtractDependencies1,
            options: options.clone(),
            protocol: 2,
            request: UNNUMBERED,
            files: files.clone(),
            terminals: vec!["std".into()],
            request_identity: String::new(),
        };
        dependencies.request_identity = identity(&dependencies, false).unwrap();
        let wire = check(
            dependencies,
            "ExtractDependenciesRequest",
            "extract-dependencies@1",
        );
        let mut old = wire.clone();
        old.as_object_mut().unwrap().remove("protocol");
        old.as_object_mut().unwrap().remove("request_identity");
        old.as_object_mut().unwrap().remove("request");
        assert_eq!(
            wire["request_identity"],
            super::super::planning::digest(&old).unwrap()
        );
        check(
            ExtractCodeDiagnosticsRequest {
                export: export.clone(),
                operation: ExtractCodeDiagnosticsRequestOperation::ExtractCodeDiagnostics1,
                options: options.clone(),
                protocol: 99,
                request: UNNUMBERED,
                files,
                terminals: vec![],
                request_identity: "request".into(),
            },
            "ExtractCodeDiagnosticsRequest",
            "extract-code-diagnostics@1",
        );
    }

    #[test]
    fn file_set_requests_match_the_schema() {
        let options = object(&json!({"custom": [null, {"nested": true}, 42]})).unwrap();
        let snapshot: Snapshot = (&crate::artifacts::evidence::Snapshot::new(b"hello")).into();
        check(
            CollectRequest {
                markdown_tree: vec![MarkdownNode {
                    definition_span: None,
                    destination: None,
                    link_kind: None,
                    kind: MarkdownNodeKind::Document,
                    span: Span { start: 0, end: 5 },
                    parent: None,
                    level: None,
                }],
                export: "example".into(),
                operation: CollectRequestOperation::Collect,
                options: options.clone(),
                protocol: 99,
                request: UNNUMBERED,
                root: "/project".into(),
                set: "all".into(),
                path: "a.md".into(),
                snapshot,
                prose: Some(Prose {
                    text: "hello".into(),
                    words: 1,
                }),
                source: Some("hello".into()),
                data: Some(ParsedData {
                    locations: vec![DataLocation {
                        key: None,
                        pointer: String::new(),
                        value: Some(Span { start: 0, end: 5 }),
                    }],
                    value: json!("hello"),
                }),
                declarations: None,
                references: Some(FileReferences {
                    origin: ReferenceTarget {
                        project: "docs".into(),
                        path: "a.md".into(),
                        revision: "work".into(),
                    },
                    matches: vec![ReferenceMatch {
                        reference_type: "greeting".into(),
                        spelling: "hello".into(),
                        id: "hello".into(),
                        id_span: Span { start: 0, end: 5 },
                        span: Span { start: 0, end: 5 },
                        resolution: MissingReference {
                            kind: MissingReferenceKind::Missing,
                            reason: "docs:hello".into(),
                        }
                        .into(),
                    }],
                }),
                front_matter: None,
            },
            "CollectRequest",
            "collect",
        );
        let collected = CollectedFile {
            path: "a.md".into(),
            status: CollectedFileStatus::Failed,
            reason: Some("unreadable".into()),
            facts: vec![json!({"any": [null, 1]})],
        };
        check(
            CompareRequest {
                export: "example".into(),
                operation: CompareRequestOperation::Compare,
                options,
                protocol: 99,
                request: UNNUMBERED,
                root: "/project".into(),
                sets: RecordCollectedSet(
                    [(
                        "all".to_owned(),
                        CollectedSet {
                            complete: false,
                            files: vec![collected],
                        },
                    )]
                    .into(),
                ),
            },
            "CompareRequest",
            "compare",
        );
    }

    #[test]
    fn planning_request_preserves_wire_contract_and_identity() {
        let options = object(&json!({"custom": [null, {"nested": true}, 42]})).unwrap();
        let snapshot: Snapshot = (&crate::artifacts::evidence::Snapshot::new(b"hello")).into();
        let export = "example".to_owned();
        let mut plan = InputPlanRequest {
            export: export.clone(),
            operation: InputPlanRequestOperation::PlanInputs1,
            options: options.clone(),
            protocol: 2,
            request: UNNUMBERED,
            snapshot: snapshot.clone(),
            request_identity: String::new(),
            capabilities: vec![FactCapability {
                capability: "omnicaliber/headings@1".into(),
                selection: "all headings".into(),
                supported: true,
            }],
            sources: RecordAvailableSource(
                [(
                    "primary".into(),
                    AvailableSource {
                        path: "input.md".into(),
                        capabilities: vec!["omnicaliber/headings@1".into()],
                    },
                )]
                .into(),
            ),
            limits: PlanLimits {
                fields: 128,
                inputs: 32,
                name_bytes: 64,
                selector_bytes: 16384,
            },
        };
        plan.request_identity = identity(&plan, true).unwrap();
        let wire = check(plan, "InputPlanRequest", "plan-inputs@1");
        let mut old = wire.clone();
        old.as_object_mut().unwrap().remove("request_identity");
        old.as_object_mut().unwrap().remove("request");
        assert_eq!(
            wire["request_identity"],
            super::super::planning::digest(&old).unwrap()
        );
    }

    #[test]
    fn input_request_preserves_optional_plan() {
        let options = object(&json!({"custom": [null, {"nested": true}, 42]})).unwrap();
        let snapshot: Snapshot = (&crate::artifacts::evidence::Snapshot::new(b"hello")).into();
        let export = "example".to_owned();
        let mut inputs = InputCheckRequest {
            export,
            operation: InputCheckRequestOperation::CheckInputs1,
            options,
            protocol: 99,
            request: UNNUMBERED,
            plan: None,
            inputs: [(
                "headings".into(),
                InputCheckRequestInputsValue::HeadingFacts(HeadingFacts {
                    capability: "omnicaliber/headings@1".into(),
                    source: SourceIdentity {
                        role: "primary".into(),
                        path: "input.md".into(),
                    },
                    snapshot,
                    identity: "projection".into(),
                    complete: true,
                    headings: vec![HeadingFact {
                        text: "Title".into(),
                        top_level: true,
                        id: "h1".into(),
                        level: 1.try_into().unwrap(),
                        scope: "document".into(),
                        span: Span { start: 0, end: 5 },
                    }],
                }),
            )]
            .into(),
        };
        assert!(
            check(inputs.clone(), "InputCheckRequest", "check-inputs@1")
                .get("plan")
                .is_none()
        );
        inputs.plan = Some("plan-id".into());
        assert_eq!(
            check(inputs, "InputCheckRequest", "check-inputs@1")["plan"],
            "plan-id"
        );
        assert!(object(&json!(["not an object"])).is_err());
    }
}
