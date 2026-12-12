//! Typed outgoing requests; negotiated versions are stamped before serialization.
use super::protocol;
use serde::Serialize;
use serde_json::Value;

pub(super) trait HostRequest: Serialize {
    fn stamp_protocol(&mut self, protocol: i64);
}

macro_rules! host_requests {
    ($($request:ident),+ $(,)?) => {$ (
        impl HostRequest for protocol::$request {
            fn stamp_protocol(&mut self, protocol: i64) {
                self.protocol = protocol;
            }
        }
    )+};
}
host_requests!(
    AdaptRequest,
    CheckRequest,
    ReportRequest,
    InputCheckRequest,
    InputPlanRequest,
    ExtractCommentsRequest,
    ExtractDeclarationsRequest,
    ExtractDependenciesRequest,
    ExtractCodeDiagnosticsRequest
);

pub(super) fn serialize(mut request: impl HostRequest, negotiated: u32) -> Result<Value, String> {
    if !super::manifests::SUPPORTED_PROTOCOLS.contains(&negotiated) {
        return Err(format!("unsupported worker protocol {negotiated}"));
    }
    request.stamp_protocol(negotiated.into());
    serde_json::to_value(request).map_err(|error| error.to_string())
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

    fn check(request: impl HostRequest + Clone, schema_name: &str, operation: &str) -> Value {
        assert!(
            serialize(request.clone(), 99)
                .unwrap_err()
                .contains("unsupported")
        );
        let wire = serialize(request, 1).unwrap();
        let mut schema: Value = serde_json::from_str(include_str!(
            "../../schemas/worker-protocol/worker-protocol-v1.json"
        ))
        .unwrap();
        schema["$ref"] = json!(format!("#/$defs/{schema_name}"));
        jsonschema::validator_for(&schema)
            .unwrap()
            .validate(&wire)
            .unwrap();
        assert_eq!(wire["protocol"], 1);
        assert_eq!(wire["operation"], operation);
        assert_eq!(
            wire["options"],
            json!({"custom": [null, {"nested": true}, 42]})
        );
        wire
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
                snapshot: snapshot.clone(),
                source: source.clone(),
            },
            "AdaptRequest",
            "adapt",
        );
        check(
            CheckRequest {
                export: export.clone(),
                operation: CheckRequestOperation::Check,
                options: options.clone(),
                protocol: 99,
                snapshot: snapshot.clone(),
                prose: Prose {
                    text: source.clone(),
                    words: 1,
                },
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
            protocol: 1,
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
                files,
                terminals: vec![],
                request_identity: "request".into(),
            },
            "ExtractCodeDiagnosticsRequest",
            "extract-code-diagnostics@1",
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
            protocol: 1,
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
