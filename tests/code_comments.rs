//! First-party comment extraction, shared policies, and original evidence end to end.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]
mod common;

use omnicaliber_core::execution::Services;
use omnicaliber_core::{
    config::Config,
    execution::{comments, run_results::Gate},
    plugins::Cancellation,
    references::{ArtifactRef, Inventory, ReferenceIndex, ReferenceType, Scope},
};
use std::path::Path;

fn host() -> common::Checker {
    common::Checker::load(
        common::registry(),
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/plugins/code-comments-policy.json"),
    )
    .unwrap()
}

#[tokio::test]
async fn builtin_evidence_addresses_code_not_comment_copy() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("sample.rs");
    let source = "fn f() { let _s = \"ignored—string\"; }\n// café—reason\nfn g() {}\n";
    std::fs::write(&path, source).unwrap();
    let report = host()
        .run(&[path], &[], false, &Cancellation::default())
        .await
        .unwrap();
    assert_eq!(report.gate(), Gate::Clean);
    let findings = report.artifacts()[0].findings();
    assert_eq!(findings.len(), 1);
    let fragment = &findings[0].primary();
    assert_eq!(&source[fragment.span.clone()], "—");
    assert_eq!(fragment.line, 2);
    assert_eq!(fragment.column, 9);
}

#[tokio::test]
async fn parse_failure_does_not_discard_valid_findings() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("broken.rs");
    std::fs::write(&path, "// café—reason\nfn broken( {").unwrap();
    let report = host()
        .run(&[path], &[], false, &Cancellation::default())
        .await
        .unwrap();
    assert_eq!(report.gate(), Gate::Error);
    assert!(!report.artifacts()[0].findings().is_empty());
    assert!(!report.artifacts()[0].failures().is_empty());
}

#[tokio::test]
async fn comments_reuse_adr_and_relative_file_resolution() {
    let source = "// See ADR 0001 and ADR 9999.\n// [guide](../docs/guide.md) and [missing](../docs/missing.md).\nfn f() {}";
    let extraction = host()
        .host()
        .unwrap()
        .extract_comments(Path::new("sample.rs"), source, &Cancellation::default())
        .await
        .unwrap();
    let from = ArtifactRef {
        project: "self".into(),
        path: "src/sample.rs".into(),
        revision: "test".into(),
    };
    let index = ReferenceIndex::new(Inventory {
        projects: vec![Scope {
            name: "self".into(),
            complete: true,
            heading_anchors: None,
            line_links: false,
            site_routes: Vec::new(),
        }],
        targets: vec![
            from.clone(),
            ArtifactRef {
                project: "self".into(),
                path: "docs/guide.md".into(),
                revision: "test".into(),
            },
            ArtifactRef {
                project: "self".into(),
                path: "docs/decisions/0001-example.md".into(),
                revision: "test".into(),
            },
        ],
        symlinks: vec![],
        reference_types: vec![ReferenceType {
            name: "adr".into(),
            references: r"ADR (?P<id>[0-9]{4})".into(),
            definitions: Some(r"docs/decisions/(?P<id>[0-9]{4})-".into()),
            paths_from: None,
            documents: None,
            inline_code: true,
            code_blocks: false,
        }],
    })
    .unwrap();
    let config: Config =
        serde_json::from_str(r#"{"rules":{"omnicaliber/references-exist":{}}}"#).unwrap();
    let report = comments::lint(
        common::registry(),
        source,
        &extraction,
        &config,
        Services::new(None),
        Some(omnicaliber_core::execution::comments::CommentReferences {
            from: &from,
            language: Some(comments::Language::Rust),
            index: &index,
            documentation: None,
        }),
        &Cancellation::default(),
    )
    .await
    .unwrap();
    assert!(report.artifacts()[0].execution_errors().is_empty());
    assert_eq!(report.artifacts()[0].findings().len(), 2);
    let evidence: Vec<_> = report.artifacts()[0]
        .findings()
        .iter()
        .map(|finding| &source[finding.primary().span.clone()])
        .collect();
    assert!(evidence.contains(&"ADR 9999"));
    assert!(evidence.contains(&"[missing](../docs/missing.md)"));
}

#[tokio::test]
async fn blank_code_is_complete_but_unsupported_language_is_rejected() {
    let extraction = host()
        .host()
        .unwrap()
        .extract_comments(
            Path::new("sample.ts"),
            "const x = 1;",
            &Cancellation::default(),
        )
        .await
        .unwrap();
    assert_eq!(extraction.comments, []);
    assert_eq!(extraction.errors, [""; 0]);
    assert!(
        host()
            .host()
            .unwrap()
            .extract_comments(Path::new("sample.go"), "", &Cancellation::default())
            .await
            .is_err()
    );
}

struct MissingUrl;
impl omnicaliber_core::url_fetch::UrlFetcher for MissingUrl {
    fn fetch<'a>(
        &'a self,
        _url: &'a str,
        _cancel: &'a Cancellation,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = omnicaliber_core::url_fetch::FetchOutcome> + Send + 'a,
        >,
    > {
        Box::pin(async { omnicaliber_core::url_fetch::FetchOutcome::Status(404) })
    }
}

#[tokio::test]
async fn url_findings_map_to_original_comment_links() {
    let urls = omnicaliber_core::url_fetch::UrlRetrieval::new(
        std::sync::Arc::new(MissingUrl),
        omnicaliber_core::url_fetch::CacheStorage::Memory,
    );
    let source = "// [spec](https://example.invalid/missing)\nfn f() {}";
    let extraction = host()
        .host()
        .unwrap()
        .extract_comments(Path::new("sample.rs"), source, &Cancellation::default())
        .await
        .unwrap();
    let config: Config =
        serde_json::from_str(r#"{"rules":{"omnicaliber/url-reachability":{}}}"#).unwrap();
    let report = comments::lint(
        common::registry(),
        source,
        &extraction,
        &config,
        Services {
            provider: None,
            urls: Some(&urls),
            issues: None,
            project: None,
        },
        None,
        &Cancellation::default(),
    )
    .await
    .unwrap();
    assert!(report.artifacts()[0].execution_errors().is_empty());
    assert_eq!(report.artifacts()[0].findings().len(), 1);
    assert_eq!(
        &source[report.artifacts()[0].findings()[0].primary().span.clone()],
        "[spec](https://example.invalid/missing)"
    );
}

struct Contradiction;
impl omnicaliber_core::decisions::transport::DecisionTransport for Contradiction {
    fn post(
        &self,
        body: serde_json::Value,
    ) -> omnicaliber_core::decisions::transport::TransportFuture<'_> {
        Box::pin(async move {
            let answers: serde_json::Map<String, serde_json::Value> = body["questions"]
                .as_object()
                .unwrap()
                .keys()
                .map(|name| (name.clone(), serde_json::json!({"type":"noul","noul":0.99})))
                .collect();
            Ok(omnicaliber_core::decisions::transport::DecisionResponse {
                status: 200,
                retry_after: None,
                body: Box::pin(async move {
                    Some(
                        serde_json::json!({"answers":answers,"usage":{"cost":0.0}})
                            .to_string()
                            .into_bytes(),
                    )
                }),
            })
        })
    }
}

#[tokio::test]
async fn semantic_workers_use_host_models_and_ground_comment_and_code() {
    use omnicaliber_core::{
        accounting::{Account, Assumptions},
        decisions::{OpenRouter, OpenRouterConfig},
    };
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("sample.rs");
    let source = "// Returns zero.\nfn f() -> i32 { 1 }\n";
    std::fs::write(&path, source).unwrap();
    let assumptions = Assumptions::parse(r#"{"source":"offline fixture","budget_usd":1,"models":{"test":{"per_request":0.01,"input_per_million":0,"output_per_million":0,"bytes_per_token":4,"output_tokens":0}}}"#).unwrap();
    let provider = OpenRouter::with_transport(
        OpenRouterConfig {
            model: "test".into(),
            concurrency: 1,
            max_retries: 0,
            timeout_seconds: 5,
        },
        std::sync::Arc::new(Contradiction),
        "test",
    )
    .unwrap()
    .with_account(Account::new(assumptions, false).unwrap())
    .unwrap();
    let host = common::Checker::load(
        common::registry(),
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("plugins/code-comments/semantic-policy.json"),
    )
    .unwrap()
    .with_models(provider);
    let report = host
        .run(
            &[path],
            &["comment-policy/consistent-with-code".into()],
            false,
            &Cancellation::default(),
        )
        .await
        .unwrap();
    assert_eq!(
        report.gate(),
        Gate::Findings,
        "{}",
        serde_json::to_string(&report).unwrap()
    );
    let finding = &report.artifacts()[0].findings()[0];
    assert!(
        finding
            .fragments()
            .iter()
            .any(|fragment| fragment.excerpt.contains("Returns zero"))
    );
    assert!(
        finding
            .fragments()
            .iter()
            .any(|fragment| fragment.excerpt.contains("fn f()"))
    );
    for fragment in finding.fragments() {
        assert_eq!(&source[fragment.span.clone()], fragment.excerpt);
    }
}

#[tokio::test]
async fn invalid_extractor_evidence_is_rejected_before_checks() {
    let source = "// é\nfn f() {}";
    let valid = serde_json::json!({
        "snapshot": omnicaliber_core::artifacts::evidence::Snapshot::new(source.as_bytes()),
        "comments": [{"span":{"start":0,"end":5}, "fragments":[{"text":"é","span":{"start":3,"end":5}}], "context":null, "context_complete":false, "documentation":false}], "errors":[],
    });
    let config: Config = serde_json::from_str(r#"{"rules":{}}"#).unwrap();
    for (pointer, value, expected) in [
        (
            "/snapshot/byte_length",
            serde_json::json!(0),
            "snapshot mismatch",
        ),
        (
            "/comments/0/fragments/0/span/end",
            serde_json::json!(4),
            "invalid comment source span",
        ),
        (
            "/comments/0/fragments/0/text",
            serde_json::json!("invented"),
            "literal text",
        ),
        (
            "/comments/0/context_complete",
            serde_json::json!(true),
            "missing context",
        ),
    ] {
        let mut changed = valid.clone();
        *changed.pointer_mut(pointer).unwrap() = value;
        let extraction = serde_json::from_value(changed).unwrap();
        let error = comments::lint(
            common::registry(),
            source,
            &extraction,
            &config,
            Services::new(None),
            None,
            &Cancellation::default(),
        )
        .await
        .unwrap_err();
        assert!(error.contains(expected), "{error}");
    }
}

#[tokio::test]
async fn rustdoc_symbols_remain_unavailable_and_code_samples_are_excluded() {
    let source = "/// ```rust\n/// let _ = \"ignored—sample\";\n/// ```\n///\n/// [symbol](crate::Missing)\nfn f() {}";
    let extraction = host()
        .host()
        .unwrap()
        .extract_comments(Path::new("sample.rs"), source, &Cancellation::default())
        .await
        .unwrap();
    let from = ArtifactRef {
        project: "self".into(),
        path: "sample.rs".into(),
        revision: "test".into(),
    };
    let index = ReferenceIndex::new(Inventory {
        projects: vec![Scope {
            name: "self".into(),
            complete: true,
            heading_anchors: None,
            line_links: false,
            site_routes: Vec::new(),
        }],
        targets: vec![from.clone()],
        symlinks: vec![],
        reference_types: vec![],
    })
    .unwrap();
    let config: Config = serde_json::from_str(
        r#"{"rules":{"omnicaliber/no-em-dash":{},"omnicaliber/references-exist":{}}}"#,
    )
    .unwrap();
    let report = comments::lint(
        common::registry(),
        source,
        &extraction,
        &config,
        Services::new(None),
        Some(omnicaliber_core::execution::comments::CommentReferences {
            from: &from,
            language: Some(comments::Language::Rust),
            index: &index,
            documentation: None,
        }),
        &Cancellation::default(),
    )
    .await
    .unwrap();
    assert!(report.artifacts()[0].findings().is_empty());
    assert!(
        report.artifacts()[0]
            .execution_errors()
            .iter()
            .any(|error| error.message.contains("language-aware resolver"))
    );
    let empty = host()
        .host()
        .unwrap()
        .extract_comments(
            Path::new("sample.rs"),
            "fn f() {}",
            &Cancellation::default(),
        )
        .await
        .unwrap();
    let unsupported: Config =
        serde_json::from_str(r#"{"rules":{"omnicaliber/heading-increment":{}}}"#).unwrap();
    assert!(
        comments::lint(
            common::registry(),
            "fn f() {}",
            &empty,
            &unsupported,
            Services::new(None),
            None,
            &Cancellation::default()
        )
        .await
        .is_err()
    );
}

#[tokio::test]
async fn prose_workers_keep_valid_findings_when_parsing_is_incomplete() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let dir = tempfile::tempdir().unwrap();
    let policy = serde_json::json!({
        "plugins":[
            {"manifest":root.join("examples/plugins/phrases.json"),"version":"1.0.0"}
        ],
        "rules":{"phrases/avoid":{"options":{"phrase":"café"}}},
    });
    std::fs::write(dir.path().join("policy.json"), policy.to_string()).unwrap();
    let path = dir.path().join("sample.rs");
    let source = "// café rationale\nfn broken( {";
    std::fs::write(&path, source).unwrap();
    let report = common::Checker::load(common::registry(), &dir.path().join("policy.json"))
        .unwrap()
        .run(&[path], &[], false, &Cancellation::default())
        .await
        .unwrap();
    assert_eq!(report.gate(), Gate::Error);
    assert_eq!(report.artifacts()[0].findings().len(), 1);
    assert_eq!(
        report.artifacts()[0].findings()[0].primary().excerpt,
        "café"
    );
    assert!(!report.artifacts()[0].failures().is_empty());
}

#[tokio::test]
async fn a_baseline_keeps_acceptances_visible_and_blocks_new_findings() {
    use omnicaliber_core::finding_management::baseline::Baseline;

    let directory = tempfile::tempdir().unwrap();
    let policy = directory.path().join("policy.json");
    let rules = r#"{"rules": {"omnicaliber/no-em-dash": {"severity": "error"}}}"#;
    std::fs::write(&policy, rules).unwrap();
    let host = common::Checker::load(common::registry(), &policy).unwrap();
    let path = directory.path().join("sample.rs");
    let source = "// Accepted rationale — retained for this test.\nfn example() {}\n";
    std::fs::write(&path, source).unwrap();
    let cancel = Cancellation::default();
    let original = host
        .run(std::slice::from_ref(&path), &[], false, &cancel)
        .await
        .unwrap();
    assert_eq!(original.gate(), Gate::Findings);
    let baseline = Baseline::from_report(&original).unwrap();
    for prefix in ["", "\n"] {
        std::fs::write(&path, format!("{prefix}{source}")).unwrap();
        let mut report = host
            .run(std::slice::from_ref(&path), &[], false, &cancel)
            .await
            .unwrap();
        baseline.apply(&mut report).unwrap();
        assert_eq!(report.gate(), Gate::Clean);
        assert_eq!(report.artifacts()[0].findings().len(), 1);
        assert!(report.artifacts()[0].findings()[0].accepted());
    }
    std::fs::write(&path, format!("{source}// New rationale — must block.\n")).unwrap();
    let mut report = host
        .run(std::slice::from_ref(&path), &[], false, &cancel)
        .await
        .unwrap();
    baseline.apply(&mut report).unwrap();
    assert_eq!(report.gate(), Gate::Findings);
    assert_eq!(
        report.artifacts()[0]
            .findings()
            .iter()
            .filter(|f| f.accepted())
            .count(),
        1
    );
    assert_eq!(
        report.artifacts()[0]
            .findings()
            .iter()
            .filter(|f| !f.accepted())
            .count(),
        1
    );

    std::fs::write(&path, format!("{source}fn broken( {{")).unwrap();
    let mut report = host.run(&[path], &[], false, &cancel).await.unwrap();
    assert!(Baseline::from_report(&report).is_err());
    baseline.apply(&mut report).unwrap();
    assert_eq!(report.gate(), Gate::Error);
    assert!(!report.artifacts()[0].findings().is_empty());
    assert!(!report.artifacts()[0].failures().is_empty());
}

#[tokio::test]
async fn documentation_resolver_preserves_unavailable_rendered_links() {
    use comments::{CommentReferences, DocumentationReferences};
    use omnicaliber_core::references::Resolution;

    struct Renderer;
    impl DocumentationReferences for Renderer {
        fn validate(&self, _body: &str, _from: &ArtifactRef) -> Result<(), String> {
            Ok(())
        }
        fn resolve(&self, _body: &str, destination: &str, from: &ArtifactRef) -> Resolution {
            if destination == "crate::Known" {
                Resolution::Resolved(from.clone())
            } else {
                Resolution::Unavailable("rendered documentation inventory missing".into())
            }
        }
    }
    let source = "/// [known](crate::Known) and [page](struct.Known.html).\nfn f() {}";
    let extraction = host()
        .host()
        .unwrap()
        .extract_comments(Path::new("sample.rs"), source, &Cancellation::default())
        .await
        .unwrap();
    let from = ArtifactRef {
        project: "self".into(),
        path: "sample.rs".into(),
        revision: "test".into(),
    };
    let index = ReferenceIndex::new(Inventory {
        projects: vec![Scope {
            name: "self".into(),
            complete: true,
            heading_anchors: None,
            line_links: false,
            site_routes: Vec::new(),
        }],
        targets: vec![from.clone()],
        symlinks: vec![],
        reference_types: vec![],
    })
    .unwrap();
    let config: Config =
        serde_json::from_str(r#"{"rules":{"omnicaliber/references-exist":{}}}"#).unwrap();
    let report = comments::lint(
        common::registry(),
        source,
        &extraction,
        &config,
        Services::new(None),
        Some(CommentReferences {
            from: &from,
            language: Some(comments::Language::Rust),
            index: &index,
            documentation: Some(&Renderer),
        }),
        &Cancellation::default(),
    )
    .await
    .unwrap();
    assert!(report.artifacts()[0].findings().is_empty());
    assert_eq!(report.artifacts()[0].execution_errors().len(), 1);
    assert!(
        report.artifacts()[0].execution_errors()[0]
            .message
            .contains("rendered documentation inventory missing")
    );
}

#[tokio::test]
async fn rustdoc_shortcuts_cannot_pass_without_renderer_coverage() {
    let source = "/// See [`Missing`].\nfn example() {}";
    let extraction = host()
        .host()
        .unwrap()
        .extract_comments(Path::new("sample.rs"), source, &Cancellation::default())
        .await
        .unwrap();
    let from = ArtifactRef {
        project: "self".into(),
        path: "sample.rs".into(),
        revision: "test".into(),
    };
    let index = ReferenceIndex::new(Inventory {
        projects: vec![Scope {
            name: "self".into(),
            complete: true,
            heading_anchors: None,
            line_links: false,
            site_routes: Vec::new(),
        }],
        targets: vec![from.clone()],
        symlinks: vec![],
        reference_types: vec![],
    })
    .unwrap();
    let config: Config =
        serde_json::from_str(r#"{"rules":{"omnicaliber/references-exist":{}}}"#).unwrap();
    let report = comments::lint(
        common::registry(),
        source,
        &extraction,
        &config,
        Services::new(None),
        Some(comments::CommentReferences {
            from: &from,
            language: Some(comments::Language::Rust),
            index: &index,
            documentation: None,
        }),
        &Cancellation::default(),
    )
    .await
    .unwrap();
    assert!(report.artifacts()[0].findings().is_empty());
    assert!(
        report.artifacts()[0]
            .execution_errors()
            .iter()
            .any(|error| {
                error
                    .message
                    .contains("shortcuts require a language-aware resolver")
            })
    );
}

#[tokio::test]
async fn reference_rules_without_comment_references_fail_once_per_file() {
    let source = "// See [a](a.md).\nfn f() {}\n// See [b](b.md).\nfn g() {}";
    let extraction = host()
        .host()
        .unwrap()
        .extract_comments(Path::new("sample.rs"), source, &Cancellation::default())
        .await
        .unwrap();
    let config: Config =
        serde_json::from_str(r#"{"rules":{"omnicaliber/references-exist":{}}}"#).unwrap();
    let report = comments::lint(
        common::registry(),
        source,
        &extraction,
        &config,
        Services::new(None),
        None,
        &Cancellation::default(),
    )
    .await
    .unwrap();
    let artifact = &report.artifacts()[0];
    assert!(artifact.findings().is_empty());
    assert!(artifact.execution_errors().is_empty());
    assert_eq!(artifact.failures().len(), 1);
    assert!(
        artifact.failures()[0]
            .message
            .contains("no comment references")
    );
}
