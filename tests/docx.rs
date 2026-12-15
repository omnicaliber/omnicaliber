//! DOCX subprocess adapter failures and retained diagnostics.
#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "test fixtures")]
mod common;
use omnicaliber_core::docx::Xberg;
use std::time::Duration;

fn executable(body: &str) -> (tempfile::TempDir, Xberg) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("xberg");
    common::write_executable(&path, &format!("#!/bin/sh\n{body}\n"));
    let backend = Xberg::new(path);
    (dir, backend)
}

#[tokio::test]
async fn retains_successful_stderr_and_checks_captured_input() {
    let (_dir, backend) = executable(
        r#"
if [ "$1" = --version ]; then echo 'xberg 1.5.5'; exit; fi
[ "$1" = extract ] && [ "$2" = --stdin ] || exit 3
[ "$(cat)" = 'captured bytes' ] || exit 4
echo 'optional part unreadable' >&2
echo '{"result":{"content":"usable text", "mime_type":"application/vnd.openxmlformats-officedocument.wordprocessingml.document", "processing_warnings":[{"message":"missing footer"}]}}'
"#,
    );
    let result = backend.extract(b"captured bytes").await.unwrap();
    assert_eq!(result.result["content"], "usable text");
    assert!(result.has_warnings());
    assert!(result.diagnostics[0].contains("optional part unreadable"));
}

#[tokio::test]
async fn rejects_wrong_version_nonzero_exit_timeout_and_empty_input() {
    let (_dir, backend) = executable("echo 'xberg 1.6.0'");
    assert!(
        backend
            .extract(b"data")
            .await
            .unwrap_err()
            .contains("expected xberg")
    );
    assert!(backend.extract(b"").await.is_err());
    let (_dir, backend) = executable("echo 'broken package' >&2; exit 3");
    assert!(
        backend
            .extract(b"data")
            .await
            .unwrap_err()
            .contains("broken package")
    );
    let (_dir, backend) = executable("exec sleep 5");
    assert!(
        backend
            .with_timeout(Duration::from_millis(20))
            .extract(b"data")
            .await
            .unwrap_err()
            .contains("timed out")
    );
}

/// Run with `XBERG_EXECUTABLE` set to the pinned CLI, then `--ignored`.
#[tokio::test]
#[ignore = "requires an installed Xberg 1.5.5 CLI"]
async fn real_xberg_preserves_text_order_and_declared_visibility() {
    let backend = Xberg::new(std::env::var_os("XBERG_EXECUTABLE").unwrap_or("xberg".into()));
    let extraction = backend
        .extract(include_bytes!("../examples/docx/sample.docx"))
        .await
        .unwrap();
    let text = extraction.result["content"].as_str().unwrap();
    assert!(text.contains("Café & tea"), "{text}");
    assert!(
        text.contains("Review this\u{2014}before publication."),
        "{text}"
    );
    assert!(text.find("Table text.").unwrap() < text.find("Check the totals before").unwrap());
    assert!(!text.contains("Hidden draft."), "{text}");
    assert!(!extraction.has_warnings(), "{extraction:?}");
    assert!(backend.extract(b"truncated package").await.is_err());
}

#[tokio::test]
async fn node_mapping_preserves_duplicates_cells_and_omissions() {
    let (_dir, backend) = executable(
        r#"
if [ "$1" = --version ]; then echo 'xberg 1.5.5'; exit; fi
cat >/dev/null
echo '{"result":{"content":"flattened text deliberately differs", "mime_type":"application/vnd.openxmlformats-officedocument.wordprocessingml.document", "document":{"nodes":[
{"id":"one","content_layer":"body","content":{"node_type":"paragraph","text":"Café 😀"}},
{"id":"two","content_layer":"body","content":{"node_type":"paragraph","text":"Café 😀"}},
{"id":"table","content_layer":"body","content":{"node_type":"table","grid":{"cells":[{"row":0,"col":1,"content":"Cell"}]}}},
{"id":"unsupported","content_layer":"footer","content":{"node_type":"drawing"}}
]}}}'
"#,
    );
    let extraction = backend.extract(b"package").await.unwrap();
    let mapped = extraction.mapped_text().unwrap();
    assert_eq!(mapped.text(), "Café 😀\n\nCafé 😀\n\nCell");
    let all = mapped.fragments("support", 0..mapped.text().len()).unwrap();
    assert_eq!(all.len(), 3);
    assert_eq!(all[0].location.node_id, "one");
    assert_eq!(all[1].location.node_id, "two");
    assert_eq!(all[2].location.cell, Some([0, 1]));
    assert_eq!(mapped.omissions().len(), 1);
    assert!(mapped.omissions()[0].contains("drawing"));
}

/// `lint_file` runs DOCX prose rules over Xberg's mapped text through the
/// configured `docx-text` extractor, and keeps every extraction gap beside the
/// findings (ADR 0055).
#[tokio::test]
async fn lint_file_checks_docx_text_and_retains_its_gaps() {
    use omnicaliber_core::{
        artifacts::{evidence::Location, structured::Selection},
        cancellation::Cancellation,
        execution::{
            run_results::{Gate, OutcomeStatus},
            views::{FileInput, FileRequest, HostServices, lint_file},
        },
        extractors::ExtractorConfig,
        formats::Format,
    };
    let (dir, _) = executable(
        r#"
if [ "$1" = --version ]; then echo 'xberg 1.5.5'; exit; fi
cat >/dev/null
echo 'optional part unreadable' >&2
echo '{"result":{"content":"ignored", "mime_type":"application/vnd.openxmlformats-officedocument.wordprocessingml.document", "processing_warnings":[{"message":"missing footer"}], "document":{"nodes":[
{"id":"one","content_layer":"body","content":{"node_type":"paragraph","text":"Review this—before publication."}},
{"id":"figure","content_layer":"body","content":{"node_type":"drawing"}}
]}}}'
"#,
    );
    let config: ExtractorConfig = serde_json::from_value(serde_json::json!({
        "docx-text": {"backend": "xberg", "command": dir.path().join("xberg")}
    }))
    .unwrap();
    let extractors = config
        .resolve(
            dir.path(),
            omnicaliber_core::extractors::ConfiguredPrograms::Allowed,
        )
        .unwrap();
    let rules = [common::rule(
        "omnicaliber/no-em-dash",
        serde_json::json!({}),
    )];
    let selection = Selection::default().compile().unwrap();
    let report = lint_file(
        FileRequest {
            format: Format::Docx,
            input: FileInput::Bytes(b"PK package"),
            rules: &rules,
            selection: &selection,
            types: None,
            project: None,
            workers: None,
            left_out: &[],
            unread_is_reported: false,
            file_sets: None,
            linked: None,
        },
        HostServices {
            extractors: Some(&extractors),
            ..HostServices::default()
        },
        &Cancellation::default(),
    )
    .await
    .unwrap();
    let [artifact] = report.artifacts() else {
        panic!("expected one artifact: {report:?}");
    };
    assert!(artifact.failures().is_empty(), "{:?}", artifact.failures());
    let [finding] = artifact.findings() else {
        panic!("expected one finding: {:?}", artifact.findings());
    };
    assert_eq!(finding.derivations, ["docx-text"]);
    assert!(matches!(
        finding.primary().evidence.locations(),
        [Location::DerivedNode { node, .. }] if node.node_id == "one"
    ));
    let outcomes: Vec<_> = artifact
        .outcomes()
        .iter()
        .map(|outcome| (outcome.target.as_str(), outcome.status))
        .collect();
    assert_eq!(
        outcomes,
        [
            ("coverage", OutcomeStatus::Inconclusive),
            ("omission-0", OutcomeStatus::Failed),
            ("diagnostic-0", OutcomeStatus::Failed),
            ("warning-0", OutcomeStatus::Failed),
        ]
    );
    assert!(artifact.outcomes().iter().all(|o| o.input == "docx-text"));
    assert!(artifact.completed().is_empty(), "coverage is inconclusive");
    assert_eq!(report.gate(), Gate::Error);
}

/// Run a DOCX prose rule through `lint_file` and return its failure messages.
async fn docx_text_failures(
    extractors: Option<&omnicaliber_core::extractors::Extractors>,
    cancel: &omnicaliber_core::cancellation::Cancellation,
) -> Vec<String> {
    use omnicaliber_core::{
        artifacts::structured::Selection,
        execution::views::{FileInput, FileRequest, HostServices, lint_file},
        formats::Format,
    };
    let rules = [common::rule(
        "omnicaliber/no-em-dash",
        serde_json::json!({}),
    )];
    let selection = Selection::default().compile().unwrap();
    let report = lint_file(
        FileRequest {
            format: Format::Docx,
            input: FileInput::Bytes(b"PK package"),
            rules: &rules,
            selection: &selection,
            types: None,
            project: None,
            workers: None,
            left_out: &[],
            unread_is_reported: false,
            file_sets: None,
            linked: None,
        },
        HostServices {
            extractors,
            ..HostServices::default()
        },
        cancel,
    )
    .await
    .unwrap();
    report
        .artifacts()
        .iter()
        .flat_map(omnicaliber_core::execution::run_results::ArtifactReport::failures)
        .map(|failure| failure.message.clone())
        .collect()
}

#[tokio::test]
async fn docx_text_without_an_extractor_or_after_cancellation_fails_by_route() {
    use omnicaliber_core::{cancellation::Cancellation, extractors::ExtractorConfig};
    assert_eq!(
        docx_text_failures(None, &Cancellation::default()).await,
        ["docx -[docx-text]-> text: mapped-prose unavailable: the host runs no extractors"]
    );
    let (dir, _) = executable("exec sleep 5");
    let config: ExtractorConfig = serde_json::from_value(serde_json::json!({
        "docx-text": {"backend": "xberg", "command": dir.path().join("xberg")}
    }))
    .unwrap();
    let extractors = config
        .resolve(
            dir.path(),
            omnicaliber_core::extractors::ConfiguredPrograms::Allowed,
        )
        .unwrap();
    let cancel = Cancellation::default();
    cancel.cancel();
    assert_eq!(
        docx_text_failures(Some(&extractors), &cancel).await,
        ["docx -[docx-text]-> text: mapped-prose: cancelled"]
    );
}
