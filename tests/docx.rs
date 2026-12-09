//! DOCX subprocess adapter failures and retained diagnostics.
#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "test fixtures")]
use omnicaliber_core::docx::Xberg;
use std::{fs, os::unix::fs::PermissionsExt, time::Duration};

fn executable(body: &str) -> (tempfile::TempDir, Xberg) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("xberg");
    fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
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
