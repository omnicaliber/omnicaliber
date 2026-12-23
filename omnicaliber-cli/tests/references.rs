//! Reference resolution contracts and CLI behavior.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
use omnicaliber_core::{
    artifacts::markdown::Document,
    references::{
        ArtifactRef, CodeText, HeadingAnchors, Inventory, PathBase, ReferenceIndex, ReferenceKind,
        ReferencePattern, ReferenceResolver, ReferenceType, Resolution, Scope, Symlink,
        SymlinkTarget,
    },
};

fn target(project: &str, path: &str) -> ArtifactRef {
    ArtifactRef {
        project: project.into(),
        path: path.into(),
        revision: "revision-a".into(),
    }
}
fn adr_type() -> ReferenceType {
    ReferenceType {
        name: "adr".into(),
        references: r"\b(?:(?P<project>[A-Za-z0-9_-]+):)?ADR-(?P<id>[0-9]{4})\b".into(),
        definitions: Some(r"^docs/decisions/(?P<id>[0-9]{4})-[^/]+\.md$".into()),
        paths_from: None,
        documents: None,
        inline_code: true,
        code_blocks: false,
    }
}
fn inventory() -> Inventory {
    Inventory {
        projects: vec![
            Scope {
                name: "local".into(),
                complete: true,
                heading_anchors: None,
                line_links: false,
                site_routes: Vec::new(),
            },
            Scope {
                name: "platform".into(),
                complete: true,
                heading_anchors: None,
                line_links: false,
                site_routes: Vec::new(),
            },
        ],
        targets: vec![
            target("local", "README.md"),
            target("local", "docs/decisions/0001-storage.md"),
            target("platform", "docs/decisions/0002-api.md"),
            target("local", "images/café logo.png"),
        ],
        symlinks: vec![],
        reference_types: vec![adr_type()],
    }
}
/// Apply the existence policy to the index's own extraction, as
/// `omnicaliber/references-exist` does.
fn check(
    index: &ReferenceIndex,
    document: &Document<'_>,
    from: &ArtifactRef,
) -> omnicaliber_core::rules::CheckResult {
    omnicaliber_core::rules::references::check_references(
        "omnicaliber/references-exist",
        document,
        from,
        &index.extract(document, from),
        index,
        &omnicaliber_core::finding_management::suppressions::Suppressions::new(document),
    )
}
fn symbol(id: &str, project: Option<&str>) -> ReferenceKind {
    ReferenceKind::Symbol {
        reference_type: "adr".into(),
        id: id.into(),
        project: project.map(str::to_owned),
    }
}

#[test]
fn identifiers_resolve_with_project_scope_and_provenance() {
    let index = ReferenceIndex::new(inventory()).unwrap();
    let from = target("local", "README.md");
    assert_eq!(
        index.resolve(&symbol("0001", None), &from),
        Resolution::Resolved(target("local", "docs/decisions/0001-storage.md"))
    );
    assert!(matches!(
        index.resolve(&symbol("0002", None), &from),
        Resolution::Missing(_)
    ));
    assert_eq!(
        index.resolve(&symbol("0002", Some("platform")), &from),
        Resolution::Resolved(target("platform", "docs/decisions/0002-api.md"))
    );
    assert!(matches!(
        index.resolve(&symbol("0001", Some("unknown")), &from),
        Resolution::Unavailable(_)
    ));
    assert!(matches!(
        index.resolve(&symbol("1", None), &from),
        Resolution::Missing(_)
    ));
}

#[test]
fn duplicate_ids_are_ambiguous_and_incomplete_scopes_cannot_prove_uniqueness() {
    let mut data = inventory();
    data.targets
        .push(target("local", "docs/decisions/0001-other.md"));
    let index = ReferenceIndex::new(data).unwrap();
    let Resolution::Ambiguous(candidates) =
        index.resolve(&symbol("0001", None), &target("local", "README.md"))
    else {
        panic!("expected ambiguous reference")
    };
    assert_eq!(candidates.len(), 2);
    let mut data = inventory();
    data.projects[0].complete = false;
    let index = ReferenceIndex::new(data).unwrap();
    for id in ["0001", "9999"] {
        assert!(matches!(
            index.resolve(&symbol(id, None), &target("local", "README.md")),
            Resolution::Unavailable(_)
        ));
    }
}

#[test]
fn extraction_preserves_utf8_spans_and_configurable_code_scope() {
    let source = "Café ADR-0001 and `platform:ADR-0002`.\n\n```text\nADR-0003\n```\n\n    ADR-0004\n\n<!-- ADR-0005 -->\n\nADR-0006 [link](ADR-0007)";
    let document = Document::parse(source);
    let index = ReferenceIndex::new(inventory()).unwrap();
    let symbols: Vec<_> = index
        .extract(&document, &target("local", "README.md"))
        .into_iter()
        .filter(|r| matches!(r.kind, ReferenceKind::Symbol { .. }))
        .map(|r| source[r.span].to_owned())
        .collect();
    assert_eq!(symbols, ["ADR-0001", "platform:ADR-0002", "ADR-0006"]);
    let mut data = inventory();
    data.reference_types[0].inline_code = false;
    let index = ReferenceIndex::new(data).unwrap();
    assert_eq!(
        index
            .extract(&document, &target("local", "README.md"))
            .iter()
            .filter(|r| matches!(r.kind, ReferenceKind::Symbol { .. }))
            .count(),
        2
    );
}

#[test]
fn local_links_resolve_relative_root_and_percent_encoded_paths() {
    let index = ReferenceIndex::new(inventory()).unwrap();
    let from = target("local", "docs/guide.md");
    for path in [
        "../README.md",
        "/README.md",
        "../images/%63%61%66%C3%A9%20logo.png",
        "../README.md?raw=1",
    ] {
        assert!(
            matches!(
                index.resolve(&ReferenceKind::File(path.into()), &from),
                Resolution::Resolved(_)
            ),
            "{path}"
        );
    }
    assert!(matches!(
        index.resolve(&ReferenceKind::File("../../outside.md".into()), &from),
        Resolution::Missing(_)
    ));
    for path in ["../README.md#absent", "bad%xx"] {
        assert!(matches!(
            index.resolve(&ReferenceKind::File(path.into()), &from),
            Resolution::Unavailable(_)
        ));
    }
    let document = Document::parse(
        "[web](https://example.com) ![image](../images/%63%61%66%C3%A9%20logo.png) [local][x]\n\n[x]: ../README.md",
    );
    let report = check(&index, &document, &from);
    assert!(report.findings.is_empty());
    assert!(report.errors.is_empty());
    assert_eq!(index.extract(&document, &from).len(), 2);
}

#[test]
fn email_autolinks_are_not_file_references() {
    let index = ReferenceIndex::new(inventory()).unwrap();
    let from = target("local", "README.md");
    let document =
        Document::parse("Mail <support@example.com> about the [notes](missing@example.md).");
    let references = index.extract(&document, &from);
    assert_eq!(references.len(), 1);
    assert_eq!(
        references[0].kind,
        ReferenceKind::File("missing@example.md".into())
    );
    let report = check(&index, &document, &from);
    assert!(report.errors.is_empty());
    assert_eq!(report.findings.len(), 1);
    assert_eq!(
        &document.source()[report.findings[0].span.clone()],
        "[notes](missing@example.md)"
    );
}

fn directory(path: &str) -> Resolution {
    Resolution::Directory {
        project: "local".into(),
        path: path.into(),
    }
}

#[test]
fn links_to_directories_resolve_when_the_inventory_has_an_entry_below_them() {
    let mut data = inventory();
    data.targets.push(target("local", "docs-site/index.md"));
    data.targets.push(target("platform", "vendor/lib.md"));
    let index = symlink_index(
        vec![
            link("records", "docs/decisions"),
            link("links/home.md", "README.md"),
        ],
        data,
    )
    .unwrap();
    let resolve = |path: &str, from: &str| {
        index.resolve(&ReferenceKind::File(path.into()), &target("local", from))
    };
    for path in [
        "docs",
        "docs/",
        "./docs/",
        "/docs/",
        "docs/?plain=1",
        "docs/#",
    ] {
        assert_eq!(resolve(path, "README.md"), directory("docs"), "{path}");
    }
    assert_eq!(resolve("../docs/", "docs/guide.md"), directory("docs"));
    for path in [".", "./", "/", "docs/.."] {
        assert_eq!(resolve(path, "README.md"), directory(""), "{path}");
    }
    assert_eq!(
        resolve("records/", "README.md"),
        directory("docs/decisions")
    );
    // A directory that holds only a symlink is in a checkout too.
    assert_eq!(resolve("links/", "README.md"), directory("links"));
    // A name's prefix and another project's directory aren't directories here.
    for path in ["doc", "docs/dec", "absent/", "vendor/"] {
        assert!(
            matches!(resolve(path, "README.md"), Resolution::Missing(_)),
            "{path}"
        );
    }
    assert!(matches!(
        resolve("docs/#guide", "README.md"),
        Resolution::Unavailable(_)
    ));
    assert_eq!(
        resolve("README.md/", "docs/guide.md"),
        Resolution::Missing("local:docs/README.md".into())
    );
    assert_eq!(
        resolve("../README.md/", "docs/guide.md"),
        Resolution::Resolved(target("local", "README.md"))
    );
}

#[test]
fn custom_reference_types_work_without_adr_assumptions() {
    let mut data = inventory();
    data.reference_types = vec![ReferenceType {
        name: "requirement".into(),
        references: r"REQ-(?P<id>[a-z]+)".into(),
        definitions: Some(r"^requirements/(?P<id>[a-z]+)\.md$".into()),
        paths_from: None,
        documents: None,
        inline_code: true,
        code_blocks: false,
    }];
    data.targets.push(target("local", "requirements/auth.md"));
    let index = ReferenceIndex::new(data).unwrap();
    let report = check(
        &index,
        &Document::parse("REQ-auth REQ-absent"),
        &target("local", "README.md"),
    );
    assert!(report.errors.is_empty());
    assert_eq!(report.findings.len(), 1);
    assert!(report.findings[0].message.contains("absent"));
}

#[test]
fn suppressions_do_not_hide_execution_failures() {
    let index = ReferenceIndex::new(inventory()).unwrap();
    let document = Document::parse(
        "<!-- omnicaliber-disable omnicaliber/references-exist -->\nADR-9999 unknown:ADR-0001\n<!-- omnicaliber-enable omnicaliber/references-exist -->\nADR-9998",
    );
    let report = check(&index, &document, &target("local", "README.md"));
    assert_eq!(report.findings.len(), 1);
    assert_eq!(
        document.source_text(report.findings[0].span.clone()),
        Some("ADR-9998")
    );
    assert_eq!(report.errors.len(), 1);
}

#[test]
fn invalid_inventories_fail_before_checks() {
    let mut invalid = Vec::new();
    let mut data = inventory();
    data.targets.push(data.targets[0].clone());
    invalid.push(data);
    let mut data = inventory();
    data.targets[0].path = "../outside.md".into();
    invalid.push(data);
    let mut data = inventory();
    data.targets[0].revision.clear();
    invalid.push(data);
    let mut data = inventory();
    data.projects.push(data.projects[0].clone());
    invalid.push(data);
    let mut data = inventory();
    data.reference_types[0].references = "[".into();
    invalid.push(data);
    let mut data = inventory();
    data.reference_types[0].definitions = Some("no-capture".into());
    invalid.push(data);
    for data in invalid {
        assert!(ReferenceIndex::new(data).is_err());
    }
}

struct Fixture(std::path::PathBuf);
impl Fixture {
    fn new(name: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("lint-references-{name}-{}", std::process::id()));
        std::fs::create_dir_all(root.join("local/docs/decisions")).unwrap();
        std::fs::create_dir_all(root.join("platform/docs/decisions")).unwrap();
        std::fs::write(
            root.join("local/docs/decisions/0001-storage.md"),
            "decision",
        )
        .unwrap();
        std::fs::write(root.join("platform/docs/decisions/0002-api.md"), "decision").unwrap();
        std::fs::write(root.join("references.json"), r#"{"projects":[{"name":"local","root":"local","revision":"worktree"},{"name":"platform","root":"platform","revision":"commit-a"}],"reference_types":[{"name":"adr","references":"\\b(?:(?P<project>[A-Za-z0-9_-]+):)?ADR-(?P<id>[0-9]{4})\\b","definitions":"^docs/decisions/(?P<id>[0-9]{4})-[^/]+\\.md$"}]}"#).unwrap();
        std::fs::write(
            root.join("rules.json"),
            r#"{"rules":{"omnicaliber/references-exist":{}}}"#,
        )
        .unwrap();
        Self(root)
    }
    fn run(&self, text: &str, extra: &[&str]) -> std::process::Output {
        std::fs::write(self.0.join("local/README.md"), text).unwrap();
        std::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .arg("check")
            .current_dir(&self.0)
            .args(["--project", "references.json", "--config", "rules.json"])
            .args(extra)
            .arg("local/README.md")
            .output()
            .unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        #[cfg(unix)]
        let _ = std::fs::set_permissions(
            self.0.join("local/sealed"),
            std::os::unix::fs::PermissionsExt::from_mode(0o700),
        );
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn cli_indexes_unlinted_targets_and_preserves_gate_semantics() {
    let fixture = Fixture::new("gate");
    let references = "ADR-0001 platform:ADR-0002 [file](docs/decisions/0001-storage.md)";
    assert_eq!(fixture.run(references, &[]).status.code(), Some(0));
    let output = fixture.run("Café ADR-9999", &[]);
    assert_eq!(output.status.code(), Some(1));
    assert!(
        String::from_utf8(output.stdout)
            .unwrap()
            .contains("local/README.md:1:7: error: omnicaliber/references-exist")
    );
    assert_eq!(
        fixture.run("ADR-9999 unknown:ADR-0001", &[]).status.code(),
        Some(2)
    );
    assert_eq!(
        fixture
            .run("ADR-9999", &["--write-baseline", "baseline.json"])
            .status
            .code(),
        Some(0)
    );
    assert_eq!(
        fixture
            .run("ADR-9999", &["--baseline", "baseline.json"])
            .status
            .code(),
        Some(0)
    );
    assert_eq!(
        fixture
            .run("ADR-9998", &["--baseline", "baseline.json"])
            .status
            .code(),
        Some(1)
    );
    let baseline = std::fs::read(fixture.0.join("baseline.json")).unwrap();
    assert_eq!(
        fixture
            .run("unknown:ADR-0001", &["--write-baseline", "baseline.json"])
            .status
            .code(),
        Some(2)
    );
    assert_eq!(
        std::fs::read(fixture.0.join("baseline.json")).unwrap(),
        baseline
    );
    std::fs::remove_file(fixture.0.join("local/docs/decisions/0001-storage.md")).unwrap();
    assert_eq!(fixture.run("ADR-0001", &[]).status.code(), Some(1));
    std::fs::create_dir_all(fixture.0.join("local/empty")).unwrap();
    std::fs::write(fixture.0.join("overlap.json"), r#"{"projects":[{"name":"local","root":"local","revision":"a"},{"name":"nested","root":"local/empty","revision":"a"}]}"#).unwrap();
    let overlap = std::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .arg("check")
        .current_dir(&fixture.0)
        .args(["--project", "overlap.json", "local/README.md"])
        .output()
        .unwrap();
    assert_eq!(overlap.status.code(), Some(2));
    assert!(
        String::from_utf8(overlap.stderr)
            .unwrap()
            .contains("overlapping")
    );
    std::fs::write(fixture.0.join("references.json"), r#"{"projects":[{"name":"local","root":"local","revision":"worktree"},{"name":"platform","root":"platform","revision":"commit-a"}]}"#).unwrap();
    assert_eq!(fixture.run("ADR-9999", &[]).status.code(), Some(0));
    assert_eq!(fixture.run("[file](absent.md)", &[]).status.code(), Some(1));
    std::fs::remove_dir_all(fixture.0.join("platform")).unwrap();
    assert_eq!(fixture.run("ADR-0001", &[]).status.code(), Some(2));
}

#[test]
fn suppressed_reference_findings_use_their_directives() {
    let fixture = Fixture::new("suppressed");
    std::fs::write(
        fixture.0.join("rules.json"),
        r#"{"rules":{"omnicaliber/references-exist":{},"omnicaliber/suppression-reason":{"enabled":false}}}"#,
    )
    .unwrap();
    let output = fixture.run(
        "<!-- omnicaliber-disable-next-line omnicaliber/references-exist -->\n[x](missing.md)\n",
        &[],
    );
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
}

#[test]
fn cli_reports_the_rule_incomplete_without_an_inventory_entry() {
    let fixture = Fixture::new("incomplete");
    std::fs::write(fixture.0.join("outside.md"), "[file](absent.md)").unwrap();
    let outside = std::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .arg("check")
        .current_dir(&fixture.0)
        .args(["--project", "references.json", "--config", "rules.json"])
        .arg("outside.md")
        .output()
        .unwrap();
    assert_eq!(outside.status.code(), Some(2));
    assert!(
        String::from_utf8(outside.stderr)
            .unwrap()
            .contains("none of their projects contains this document")
    );
    let unloaded = std::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .arg("check")
        .current_dir(&fixture.0)
        .args(["--config", "rules.json", "outside.md"])
        .output()
        .unwrap();
    assert_eq!(unloaded.status.code(), Some(2));
    assert!(
        String::from_utf8(unloaded.stderr)
            .unwrap()
            .contains("the host supplied no project inputs")
    );
    std::fs::write(fixture.0.join("page.html"), "<a href=\"absent.html\">x</a>").unwrap();
    let html = std::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .args(["check", "--verbose"])
        .current_dir(&fixture.0)
        .args(["--project", "references.json", "--config", "rules.json"])
        .arg("page.html")
        .output()
        .unwrap();
    assert_eq!(html.status.code(), Some(0));
    let stderr = String::from_utf8(html.stderr).unwrap();
    assert!(
        stderr.lines().any(|line| {
            line.starts_with("page.html: skipped ")
                && line.contains("omnicaliber/references-exist")
                && line.ends_with("does not support HTML")
        }),
        "{stderr}"
    );
}

/// Check `local/` with an em-dash rule and a reference rule, after `prepare`
/// adds entries to the `local` project root.
#[cfg(unix)]
fn run_with_entry(
    name: &str,
    gitignore: bool,
    file: (&str, &str),
    args: &[&str],
    prepare: impl FnOnce(&std::path::Path),
) -> std::process::Output {
    let fixture = Fixture::new(name);
    let root = fixture.0.join("local");
    prepare(&root);
    std::fs::write(root.join(file.0), file.1).unwrap();
    std::fs::write(
        fixture.0.join("rules.json"),
        r#"{"rules":{"omnicaliber/no-em-dash":{"severity":"error"},"omnicaliber/references-exist":{},"omnicaliber/repeated-sentence":{},"omnicaliber/unused-suppression":{}}}"#,
    )
    .unwrap();
    std::fs::write(
        fixture.0.join("project.json"),
        serde_json::json!({"projects": [
            {"name": "local", "root": "local", "revision": "worktree", "gitignore": gitignore}
        ]})
        .to_string(),
    )
    .unwrap();
    std::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .arg("check")
        .current_dir(&fixture.0)
        .args(["--no-env-file", "--no-cache", "--config", "rules.json"])
        .args(["--project", "project.json"])
        .args(args)
        .arg(format!("local/{}", file.0))
        .output()
        .unwrap()
}

#[cfg(unix)]
fn fifo(path: &std::path::Path) {
    let made = std::process::Command::new("mkfifo").arg(path).status();
    assert!(made.unwrap().success());
}

/// An entry that can't be inventoried fails only the rules that read the
/// inventory, and never supports a missing-target finding.
#[cfg(unix)]
#[test]
fn inventory_gaps_fail_only_the_rules_that_read_the_inventory() {
    for gitignore in [false, true] {
        for (file, source) in [
            ("README.md", "Bad \u{2014} dash and [link](absent.md).\n"),
            (
                "lib.rs",
                "// Bad \u{2014} dash and [link](absent.md).\nfn f() {}\n",
            ),
        ] {
            let output = run_with_entry(
                "gap",
                gitignore,
                (file, source),
                &["--output-format", "json"],
                |root| {
                    fifo(&root.join("a-pipe"));
                    fifo(&root.join("b-pipe"));
                },
            );
            assert_eq!(output.status.code(), Some(2), "{file}");
            let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
            let artifact = &report["artifacts"][0];
            let findings = artifact["findings"].as_array().unwrap();
            assert_eq!(findings.len(), 1, "{report}");
            assert_eq!(findings[0]["rule_id"], "omnicaliber/no-em-dash", "{report}");
            let failures = artifact["failures"].to_string();
            assert!(
                failures.contains("omnicaliber/references-exist"),
                "{report}"
            );
            assert!(failures.contains("local:a-pipe: "), "{report}");
            assert!(failures.contains("(and 1 more entry)"), "{report}");
        }
    }
}

/// The failed rule might have used the bare directive, so nothing may call it
/// unused.
#[cfg(unix)]
#[test]
fn inventory_gaps_leave_bare_directives_unjudged() {
    let directive = "<!-- omnicaliber-disable-next-line -->";
    for (file, source) in [
        ("README.md", format!("{directive}\n[link](absent.md)\n")),
        (
            "lib.rs",
            format!("// {directive}\n// [link](absent.md)\nfn f() {{}}\n"),
        ),
    ] {
        for gap in [false, true] {
            let output = run_with_entry(
                "gap-directive",
                false,
                (file, &source),
                &[
                    "--rule",
                    "omnicaliber/references-exist",
                    "--rule",
                    "omnicaliber/unused-suppression",
                    "--output-format",
                    "json",
                ],
                |root| {
                    if gap {
                        fifo(&root.join("pipe"));
                    }
                },
            );
            let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
            let expected = if gap { 2 } else { 0 };
            assert_eq!(output.status.code(), Some(expected), "{file}: {report}");
            let findings = report["artifacts"][0]["findings"].as_array().unwrap();
            assert!(findings.is_empty(), "{file}: {report}");
        }
    }
}

/// Both walkers name the same first entry by its path in the project.
#[cfg(unix)]
#[test]
fn an_unreadable_directory_is_an_inventory_gap() {
    use std::os::unix::fs::PermissionsExt;
    for gitignore in [false, true] {
        let mut sealed = None;
        let output = run_with_entry(
            "gap-directory",
            gitignore,
            ("README.md", "[link](absent.md)\n"),
            &[],
            |root| {
                let directory = root.join("sealed");
                std::fs::create_dir(&directory).unwrap();
                std::fs::set_permissions(&directory, PermissionsExt::from_mode(0o000)).unwrap();
                // Root can read every directory.
                sealed = Some(std::fs::read_dir(&directory).is_err());
            },
        );
        if sealed == Some(false) {
            return;
        }
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(2), "{stderr}");
        assert!(
            stderr.contains("local:sealed: Permission denied"),
            "{stderr}"
        );
        assert!(!stderr.contains("more entr"), "{stderr}");
    }
}

/// Without the ignore rules, the inventory would hold files that it should leave
/// out, and a link to one would pass.
#[cfg(unix)]
#[test]
fn an_unreadable_gitignore_is_an_inventory_gap() {
    for (rules, code) in [(&b"build/\n"[..], 1), (&b"build/\n\xe9\n"[..], 2)] {
        let output = run_with_entry(
            "gap-gitignore",
            true,
            ("README.md", "[link](build/o.md)\n"),
            &[],
            |root| {
                std::fs::create_dir(root.join("build")).unwrap();
                std::fs::write(root.join("build/o.md"), "").unwrap();
                std::fs::write(root.join(".gitignore"), rules).unwrap();
            },
        );
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(code), "{stderr}");
        assert_eq!(stderr.contains("local:.gitignore: "), code == 2, "{stderr}");
    }
}

/// A fix pass applies the fixes of the rules that ran.
#[cfg(unix)]
#[test]
fn inventory_gaps_do_not_stop_fixes() {
    let output = run_with_entry(
        "gap-fix",
        false,
        (
            "README.md",
            "The quick brown fox jumps over the lazy dog. The quick brown fox jumps over the lazy dog.\n",
        ),
        &[
            "--rule",
            "omnicaliber/repeated-sentence",
            "--rule",
            "omnicaliber/references-exist",
            "--fix",
            "--unsafe-fixes",
        ],
        |root| fifo(&root.join("pipe")),
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(2), "{stderr}");
    assert!(stderr.contains("fixed"), "{stderr}");
    assert!(
        !stdout.contains("omnicaliber/repeated-sentence"),
        "{stdout}"
    );
    assert!(stderr.contains("local:pipe: "), "{stderr}");
}

#[cfg(unix)]
#[test]
fn inventory_gaps_do_not_affect_a_run_without_project_rules() {
    let output = run_with_entry(
        "gap-unselected",
        false,
        ("README.md", "Bad \u{2014} dash and [link](absent.md).\n"),
        &["--rule", "omnicaliber/no-em-dash"],
        |root| fifo(&root.join("pipe")),
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(!stderr.contains("pipe"), "{stderr}");
}

#[cfg(unix)]
#[test]
fn inventory_gaps_appear_in_sarif() {
    let output = run_with_entry(
        "gap-sarif",
        false,
        ("README.md", "Bad \u{2014} dash.\n"),
        &["--output-format", "sarif"],
        |root| fifo(&root.join("pipe")),
    );
    assert_eq!(output.status.code(), Some(2));
    let sarif: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let run = &sarif["runs"][0];
    assert_eq!(run["results"].as_array().unwrap().len(), 1, "{sarif}");
    assert!(
        run["invocations"].to_string().contains("local:pipe: "),
        "{sarif}"
    );
}

/// The inventory can't represent this path, because a reference never contains a
/// backslash.
#[cfg(unix)]
#[test]
fn a_backslash_in_a_file_name_is_an_inventory_gap() {
    let output = run_with_entry(
        "gap-backslash",
        false,
        ("README.md", "Bad \u{2014} dash.\n"),
        &[],
        |root| std::fs::write(root.join("a\\b.md"), "").unwrap(),
    );
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stdout).contains("omnicaliber/no-em-dash"));
    assert!(String::from_utf8_lossy(&output.stderr).contains("must not contain backslashes"));
}

#[test]
fn rule_accepts_custom_resolvers_and_rejects_invalid_source_spans() {
    use omnicaliber_core::references::Reference;
    use omnicaliber_core::rules::references::check_references;
    struct Resolver;
    impl ReferenceResolver for Resolver {
        fn resolve(&self, _: &ReferenceKind, _: &ArtifactRef) -> Resolution {
            Resolution::Missing("custom target".into())
        }
    }
    let document = Document::parse("Café ADR-0001");
    let references = vec![
        Reference {
            kind: symbol("0001", None),
            span: 6..14,
            image: false,
            in_comment: false,
        },
        Reference {
            kind: symbol("0002", None),
            span: 4..5,
            image: false,
            in_comment: false,
        },
    ];
    let report = check_references(
        "custom/reference-exists",
        &document,
        &target("local", "README.md"),
        &references,
        &Resolver,
        &omnicaliber_core::finding_management::suppressions::Suppressions::new(&document),
    );
    assert_eq!(report.findings.len(), 1);
    assert_eq!(report.findings[0].finding_code.as_deref(), Some("missing"));
    assert_eq!(report.errors.len(), 1);
}

#[test]
fn rule_defines_its_pattern_and_resolver_without_a_file_index() {
    use omnicaliber_core::rules::references::check_references;
    struct Tickets;
    impl ReferenceResolver for Tickets {
        fn resolve(&self, reference: &ReferenceKind, _: &ArtifactRef) -> Resolution {
            match reference {
                ReferenceKind::Symbol {
                    reference_type, id, ..
                } if reference_type == "ticket" && id == "42" => {
                    Resolution::Resolved(target("tracker", "issues/42"))
                }
                _ => Resolution::Missing("unknown ticket".into()),
            }
        }
    }
    let pattern =
        ReferencePattern::new("ticket", r"TICKET-(?P<id>[0-9]+)", CodeText::default()).unwrap();
    let document = Document::parse(
        "TICKET-42 TICKET-99 ADR-9999\n<!-- omnicaliber-disable-next-line tickets/exist -->\nTICKET-88",
    );
    let references = pattern.extract(&document);
    assert_eq!(references.len(), 3);
    let report = check_references(
        "tickets/exist",
        &document,
        &target("local", "README.md"),
        &references,
        &Tickets,
        &omnicaliber_core::finding_management::suppressions::Suppressions::new(&document),
    );
    assert!(report.errors.is_empty());
    assert_eq!(report.findings.len(), 1);
    assert_eq!(report.findings[0].rule_id, "tickets/exist");
    assert_eq!(
        document.source_text(report.findings[0].span.clone()),
        Some("TICKET-99")
    );
}

#[test]
fn no_symbolic_types_are_implicitly_registered() {
    let mut data = inventory();
    data.reference_types.clear();
    let index = ReferenceIndex::new(data).unwrap();
    let document = Document::parse("ADR-9999 REQ-missing [missing](absent.md)");
    let from = target("local", "README.md");
    let report = check(&index, &document, &from);
    assert_eq!(index.extract(&document, &from).len(), 1);
    assert_eq!(report.findings.len(), 1);
    assert!(report.findings[0].message.contains("absent.md"));
}

fn symlink_index(symlinks: Vec<Symlink>, data: Inventory) -> Result<ReferenceIndex, String> {
    ReferenceIndex::new(Inventory { symlinks, ..data })
}

fn link(path: &str, to: &str) -> Symlink {
    Symlink {
        project: "local".into(),
        path: path.into(),
        target: SymlinkTarget::Path(to.into()),
    }
}

fn unfollowed(path: &str, may_hold_files: bool) -> Symlink {
    Symlink {
        project: "local".into(),
        path: path.into(),
        target: SymlinkTarget::Unfollowed {
            reason: "leads nowhere".into(),
            may_hold_files,
        },
    }
}

#[test]
fn references_through_symlinks_resolve_to_their_targets() {
    let index = symlink_index(
        vec![
            link("alias.md", "README.md"),
            link("adr", "docs/decisions"),
            link("docs/up", ""),
            link("docs/adr", "adr"),
            link("a", "b/c"),
            link("b", "a"),
            unfollowed("gone", false),
        ],
        inventory(),
    )
    .unwrap();
    let resolve = |path: &str| {
        index.resolve(
            &ReferenceKind::File(path.into()),
            &target("local", "README.md"),
        )
    };
    let storage = Resolution::Resolved(target("local", "docs/decisions/0001-storage.md"));
    assert_eq!(
        resolve("alias.md"),
        Resolution::Resolved(target("local", "README.md"))
    );
    assert_eq!(resolve("adr/0001-storage.md"), storage);
    assert_eq!(resolve("docs/up/docs/up/adr/0001-storage.md"), storage);
    assert_eq!(resolve("docs/adr/0001-storage.md"), storage);
    // The message keeps the path as the author wrote it.
    assert_eq!(
        resolve("adr/absent.md"),
        Resolution::Missing("local:adr/absent.md".into())
    );
    for path in ["gone", "gone/below.md"] {
        assert_eq!(
            resolve(path),
            Resolution::Unavailable("local:gone is a symlink that leads nowhere".into())
        );
    }
    assert!(matches!(resolve("gone.md"), Resolution::Missing(_)));
    let Resolution::Unavailable(reason) = resolve("a/x.md") else {
        panic!("a symlink cycle can't be resolved")
    };
    assert!(reason.contains("too many levels"), "{reason}");
}

#[test]
fn symlinks_never_duplicate_or_hide_a_definition() {
    let resolve = |symlinks, id| {
        symlink_index(symlinks, inventory())
            .unwrap()
            .resolve(&symbol(id, None), &target("local", "README.md"))
    };
    let storage = Resolution::Resolved(target("local", "docs/decisions/0001-storage.md"));
    let record = "docs/decisions/0001-storage.md";
    assert_eq!(
        resolve(
            vec![link("docs/decisions/0001-old-name.md", record)],
            "0001"
        ),
        storage
    );
    // A symlink's own path can define an identifier for its target.
    assert_eq!(
        resolve(vec![link("docs/decisions/0007-again.md", record)], "0007"),
        storage
    );
    let broken = unfollowed("docs/decisions/0009-gone.md", false);
    assert!(matches!(
        resolve(vec![broken.clone()], "0009"),
        Resolution::Unavailable(_)
    ));
    assert!(matches!(
        resolve(vec![broken], "0008"),
        Resolution::Missing(_)
    ));
    let outside = unfollowed("shared", true);
    assert!(matches!(
        resolve(vec![outside.clone()], "0008"),
        Resolution::Unavailable(_)
    ));
    assert_eq!(resolve(vec![outside], "0001"), storage);

    let mut data = inventory();
    data.targets = vec![target("local", "records/0001-storage.md")];
    let index = symlink_index(vec![link("docs/decisions", "records")], data).unwrap();
    assert_eq!(
        index.resolve(&symbol("0001", None), &target("local", "README.md")),
        Resolution::Resolved(target("local", "records/0001-storage.md"))
    );
}

/// Records reached through a directory symlink and then a second symlink.
#[test]
fn definitions_behind_several_symlinks_are_known() {
    let resolve = |files: &[&str], symlinks: Vec<Symlink>| {
        let mut data = inventory();
        data.targets = files.iter().map(|path| target("local", path)).collect();
        symlink_index(symlinks, data)
            .unwrap()
            .resolve(&symbol("0002", None), &target("local", "README.md"))
    };
    let moved = || {
        vec![
            link("docs/decisions", "records"),
            link("records/0002-b.md", "archive/0002-b.md"),
            link("records/up", ""),
        ]
    };
    let archived = target("local", "archive/0002-b.md");
    assert_eq!(
        resolve(&["archive/0002-b.md"], moved()),
        Resolution::Resolved(archived.clone())
    );
    assert_eq!(
        resolve(&["archive/0002-b.md", "records/0002-c.md"], moved()),
        Resolution::Ambiguous(vec![archived, target("local", "records/0002-c.md")])
    );
    let broken = vec![
        link("docs/decisions", "records"),
        unfollowed("records/0002-b.md", false),
    ];
    assert_eq!(
        resolve(&["records/0001-a.md"], broken),
        Resolution::Unavailable("local:records/0002-b.md is a symlink that leads nowhere".into())
    );
}

#[test]
fn invalid_symlinks_fail_before_checks() {
    for symlinks in [
        vec![link("README.md", "images")],
        vec![link("a", "images"), link("a", "docs")],
        vec![link("../a", "images")],
        vec![link("", "images")],
        vec![link("a", "../images")],
        vec![Symlink {
            project: "unknown".into(),
            ..link("a", "images")
        }],
    ] {
        assert!(symlink_index(symlinks, inventory()).is_err());
    }
}

/// Add one symlink of each kind to the project root.
#[cfg(unix)]
fn link_everything(root: &std::path::Path) {
    use std::os::unix::fs::symlink;
    std::fs::write(root.parent().unwrap().join("outside.md"), "").unwrap();
    std::fs::write(root.join("target.md"), "").unwrap();
    std::fs::write(root.join(".gitignore"), "/ignored/\n").unwrap();
    std::fs::create_dir_all(root.join("ignored")).unwrap();
    std::fs::write(root.join("ignored/file.md"), "").unwrap();
    for (to, path) in [
        ("target.md", "alias.md"),
        ("docs/decisions", "records"),
        (".", "loop"),
        ("absent.md", "dangling.md"),
        ("cycle-b", "cycle-a"),
        ("cycle-a", "cycle-b"),
        ("../outside.md", "outside.md"),
        ("..", "parent"),
        ("../absent-checkout", "absent-checkout"),
        ("ignored", "to-ignored"),
    ] {
        symlink(to, root.join(path)).unwrap();
    }
}

#[cfg(unix)]
#[test]
fn links_follow_symlinks_inside_the_project() {
    let followed = "[a](target.md) [b](alias.md) [c](records/0001-storage.md) \
                    [d](loop/loop/records/0001-storage.md)";
    for gitignore in [false, true] {
        for (source, code, expected) in [
            (followed, 0, ""),
            ("[x](records/absent.md)", 1, "local:records/absent.md"),
            (
                "[x](dangling.md)",
                2,
                "local:dangling.md is a symlink that leads to a missing path",
            ),
            (
                "[x](cycle-a/x.md)",
                2,
                "local:cycle-a is a symlink that can't be followed",
            ),
            (
                "[x](outside.md)",
                2,
                "local:outside.md is a symlink that leads outside the project root",
            ),
            (
                "[x](absent-checkout/x.md)",
                2,
                "local:absent-checkout is a symlink that leads outside the project root",
            ),
            (
                "[x](parent/local/target.md)",
                2,
                "local:parent is a symlink that leads outside the project root",
            ),
        ] {
            let output = run_with_entry(
                "symlinks",
                gitignore,
                ("README.md", source),
                &[],
                link_everything,
            );
            let text = format!(
                "{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            assert_eq!(output.status.code(), Some(code), "{source}: {text}");
            assert!(text.contains(expected), "{source}: {text}");
        }
        let output = run_with_entry(
            "symlink-to-ignored",
            gitignore,
            ("README.md", "[x](to-ignored/file.md)"),
            &[],
            link_everything,
        );
        // A clean checkout has no ignored files, so the link isn't known to work.
        let expected = if gitignore { 2 } else { 0 };
        assert_eq!(
            output.status.code(),
            Some(expected),
            "gitignore: {gitignore}"
        );
    }
}

#[test]
fn links_to_directories_pass_when_a_checkout_has_them() {
    let add = |root: &std::path::Path| {
        std::fs::create_dir_all(root.join("docs")).unwrap();
        std::fs::create_dir_all(root.join("empty")).unwrap();
        std::fs::create_dir_all(root.join("build")).unwrap();
        std::fs::write(root.join("docs/record.md"), "# Record\n").unwrap();
        std::fs::write(root.join("build/out.md"), "# Output\n").unwrap();
        std::fs::write(root.join(".gitignore"), "build/\n").unwrap();
    };
    for (gitignore, source, missing) in [
        (
            true,
            "[a](docs) [b](docs/) [c](./docs/) [d](/docs/) [e](.) [f](/)",
            None,
        ),
        (
            true,
            "[x](absent/)",
            Some("reference target does not exist: local:absent"),
        ),
        (
            true,
            "[x](empty/)",
            Some("reference target does not exist: local:empty"),
        ),
        (
            true,
            "[x](build/)",
            Some("reference target does not exist: local:build"),
        ),
        (
            true,
            "[a](docs/) ![x](docs/)",
            Some("image target is a directory: local:docs"),
        ),
        (false, "[x](build/)", None),
    ] {
        let output = run_with_entry("directories", gitignore, ("README.md", source), &[], add);
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        let code = i32::from(missing.is_some());
        assert_eq!(output.status.code(), Some(code), "{source}: {text}");
        if let Some(message) = missing {
            assert_eq!(text.matches(message).count(), 1, "{source}: {text}");
        }
    }
}

/// Git doesn't apply these rules, but the walker does.
#[cfg(unix)]
#[test]
fn a_gitignore_that_is_a_symlink_is_an_inventory_gap() {
    for (gitignore, code) in [(false, 0), (true, 2)] {
        let output = run_with_entry(
            "symlink-gitignore",
            gitignore,
            ("README.md", "[x](target.md)"),
            &[],
            |root| {
                std::fs::write(root.join("target.md"), "").unwrap();
                std::fs::write(root.join("rules"), "target.md\n").unwrap();
                std::os::unix::fs::symlink("rules", root.join(".gitignore")).unwrap();
            },
        );
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(code), "{stderr}");
        assert_eq!(
            stderr.contains("local:.gitignore: Git"),
            gitignore,
            "{stderr}"
        );
    }
}

/// The directory is in the checkout, so its files might define an identifier.
#[cfg(unix)]
#[test]
fn a_symlink_to_an_ignored_directory_hides_definitions() {
    let fixture = Fixture::new("ignored-definitions");
    let inputs = std::fs::read_to_string(fixture.0.join("references.json"))
        .unwrap()
        .replace(r#""root":"local","#, r#""root":"local","gitignore":true,"#);
    std::fs::write(fixture.0.join("references.json"), inputs).unwrap();
    let root = fixture.0.join("local");
    std::fs::create_dir(root.join("build")).unwrap();
    std::fs::write(root.join(".gitignore"), "/build/\n").unwrap();
    std::os::unix::fs::symlink("build", root.join("linked")).unwrap();
    assert_eq!(fixture.run("ADR-9999", &[]).status.code(), Some(2));
    assert_eq!(fixture.run("ADR-0001", &[]).status.code(), Some(0));
}

/// An identifier might be defined in a directory that this checkout lacks.
#[cfg(unix)]
#[test]
fn a_broken_symlink_hides_definitions_only_outside_the_root() {
    let fixture = Fixture::new("dangling-definitions");
    let link = fixture.0.join("local/linked");
    std::os::unix::fs::symlink("cycle", fixture.0.join("cycle")).unwrap();
    for (to, code) in [
        ("../absent", 2),
        ("docs/../../absent", 2),
        ("../rules.json/below-a-file", 2),
        ("../cycle", 2),
        ("absent", 1),
        ("linked", 1),
    ] {
        let _ = std::fs::remove_file(&link);
        std::os::unix::fs::symlink(to, &link).unwrap();
        let output = fixture.run("ADR-9999", &[]);
        assert_eq!(output.status.code(), Some(code), "{to}");
        assert_eq!(fixture.run("ADR-0001", &[]).status.code(), Some(0), "{to}");
    }
}

#[cfg(unix)]
#[test]
fn a_symlink_to_a_directory_with_a_backslash_affects_only_its_references() {
    for (source, code) in [("[x](target.md)", 0), ("[x](alias/x.md)", 2)] {
        let output = run_with_entry(
            "symlink-backslash",
            false,
            ("README.md", source),
            &[],
            |root| {
                std::fs::write(root.join("target.md"), "").unwrap();
                std::fs::create_dir(root.join("a\\b")).unwrap();
                std::os::unix::fs::symlink("a\\b", root.join("alias")).unwrap();
            },
        );
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(code), "{source}: {stderr}");
    }
}

/// The pattern that the how-to guide documents.
const PATHS: &str = r"^`(?P<id>(?:[A-Za-z0-9_.-]+/)+[A-Za-z0-9_.-]+\.py)(?::[0-9]+)?`$";

fn path_type(base: PathBase) -> ReferenceType {
    ReferenceType {
        name: "python".into(),
        references: PATHS.into(),
        definitions: None,
        paths_from: Some(base),
        documents: None,
        inline_code: true,
        code_blocks: false,
    }
}

fn path_inventory(reference_type: ReferenceType) -> Inventory {
    let mut data = inventory();
    data.targets.extend([
        target("local", "src/real.py"),
        target("local", "docs/src/example.py"),
        target("platform", "src/api.py"),
    ]);
    data.reference_types = vec![reference_type];
    data
}

/// The messages that checking `source` gives, as findings and then failures.
fn check_paths(
    reference_type: ReferenceType,
    from: &str,
    source: &str,
) -> (Vec<String>, Vec<String>) {
    let index = ReferenceIndex::new(path_inventory(reference_type)).unwrap();
    let report = check(&index, &Document::parse(source), &target("local", from));
    (
        report.findings.into_iter().map(|f| f.message).collect(),
        report.errors.iter().map(ToString::to_string).collect(),
    )
}

fn missing(path: &str) -> (Vec<String>, Vec<String>) {
    (
        vec![format!("reference target does not exist: {path}")],
        vec![],
    )
}

#[test]
fn inline_code_paths_start_from_the_configured_directory() {
    use PathBase::{Document as FromDocument, Project as FromProject};
    let clean = (vec![], vec![]);
    let guide = "docs/guide.md";
    for (base, from, source, expected) in [
        (FromProject, guide, "`src/real.py`", clean.clone()),
        (FromProject, guide, "`./src/real.py`", clean.clone()),
        (FromProject, guide, "`docs/../src/real.py`", clean.clone()),
        (
            FromProject,
            guide,
            "`src/gone.py`",
            missing("local:src/gone.py"),
        ),
        (
            FromProject,
            guide,
            "`src/Real.py`",
            missing("local:src/Real.py"),
        ),
        (
            FromProject,
            guide,
            "`src/example.py`",
            missing("local:src/example.py"),
        ),
        (FromDocument, guide, "`src/example.py`", clean.clone()),
        (FromDocument, guide, "`./src/example.py`", clean.clone()),
        (FromDocument, guide, "`../src/real.py`", clean.clone()),
        (
            FromDocument,
            guide,
            "`src/real.py`",
            missing("local:docs/src/real.py"),
        ),
        (FromDocument, "README.md", "`./src/real.py`", clean),
        (
            FromDocument,
            guide,
            "`../../a/b.py`",
            missing("path escapes the project root"),
        ),
    ] {
        assert_eq!(
            check_paths(path_type(base), from, source),
            expected,
            "{base:?} {source}"
        );
    }
}

#[test]
fn documented_path_pattern_ignores_other_inline_code() {
    let source = "`python src/cmd.py --x` `gone.py` `node.js` `@scope/pkg` `src/*.py` `src/<name>.py` \
                  `src/{a,b}.py` `src/gone.py#L4` `https://example.com/a/b.py` src/prose.py\n\n\
                  ```text\n`src/fenced.py`\n```\n\n[`src/label.py`](https://example.com/)";
    assert_eq!(
        check_paths(path_type(PathBase::Project), "README.md", source),
        (vec![], vec![])
    );
}

#[test]
fn a_path_is_literal_and_its_pattern_decides_about_suffixes() {
    let check = |pattern: &str, source: &str| {
        let mut config = path_type(PathBase::Project);
        config.references = pattern.into();
        check_paths(config, "README.md", source)
    };
    let clean = (vec![], vec![]);
    assert_eq!(check(PATHS, "`src/real.py:42`"), clean);
    assert_eq!(
        check(PATHS, "`src/gone.py:42`"),
        missing("local:src/gone.py")
    );
    let all = "^`(?P<id>.+)`$";
    assert_eq!(check(all, "`/src/real.py`"), clean);
    assert_eq!(check(all, "`src/`"), clean);
    for path in [
        "src/real.py:42",
        "src/real.py#L4",
        "src/real.py?raw=1",
        "src/%72eal.py",
        "src/*.py",
    ] {
        assert_eq!(
            check(all, &format!("`{path}`")),
            missing(&format!("local:{path}"))
        );
    }
    let (findings, errors) = check(all, r"`src\real.py`");
    assert_eq!(findings, [""; 0]);
    assert!(errors[0].contains("backslash"), "{errors:?}");
}

#[test]
fn a_path_can_name_another_project() {
    let mut config = path_type(PathBase::Project);
    config.references = r"`(?:(?P<project>[a-z]+):)?(?P<id>[a-z/]+\.py)`".into();
    let check = |source| check_paths(config.clone(), "docs/guide.md", source);
    assert_eq!(check("`platform:src/api.py`"), (vec![], vec![]));
    assert_eq!(
        check("`platform:src/real.py`"),
        missing("platform:src/real.py")
    );
    let (findings, errors) = check("`unknown:src/api.py`");
    assert_eq!(findings, [""; 0]);
    assert!(errors[0].contains("absent or incomplete"), "{errors:?}");
    config.paths_from = Some(PathBase::Document);
    assert!(ReferenceIndex::new(path_inventory(config)).is_err());
}

#[test]
fn a_reference_type_can_apply_to_only_some_documents() {
    let mut config = path_type(PathBase::Project);
    config.documents = Some(vec!["CONTRIBUTING.md".into(), "docs/**/*.md".into()]);
    for (from, count) in [
        ("CONTRIBUTING.md", 1),
        ("docs/a/guide.md", 1),
        ("README.md", 0),
        ("packages/CONTRIBUTING.md", 0),
    ] {
        let (findings, errors) = check_paths(config.clone(), from, "`src/gone.py`");
        assert_eq!((findings.len(), errors.len()), (count, 0), "{from}");
    }
    let (findings, _) = check_paths(config.clone(), "README.md", "[link](gone.md)");
    assert_eq!(findings.len(), 1);
    for documents in [
        vec![],
        vec!["../README.md".into()],
        vec!["[".into()],
        vec!["!docs/**".into()],
    ] {
        config.documents = Some(documents);
        assert!(ReferenceIndex::new(path_inventory(config.clone())).is_err());
    }
}

#[test]
fn a_reference_type_names_either_identifiers_or_paths() {
    let mut both = adr_type();
    both.paths_from = Some(PathBase::Project);
    let mut neither = adr_type();
    neither.definitions = None;
    for config in [both, neither] {
        let error = ReferenceIndex::new(path_inventory(config)).err().unwrap();
        assert!(
            error.contains("either definitions or paths_from"),
            "{error}"
        );
    }
    let index = ReferenceIndex::new(path_inventory(path_type(PathBase::Project))).unwrap();
    let identifier = ReferenceKind::Symbol {
        reference_type: "python".into(),
        id: "src/real.py".into(),
        project: None,
    };
    assert!(matches!(
        index.resolve(&identifier, &target("local", "README.md")),
        Resolution::Unavailable(reason) if reason.contains("not identifiers")
    ));
}

#[test]
fn a_document_is_selected_by_any_path_that_reaches_it() {
    for (glob, count) in [("CLAUDE.md", 1), ("linked/*.md", 1), ("docs/*.md", 0)] {
        let mut config = path_type(PathBase::Project);
        config.documents = Some(vec![glob.into()]);
        let mut data = path_inventory(config);
        data.targets.push(target("local", "agents/AGENTS.md"));
        let links = vec![
            link("CLAUDE.md", "agents/AGENTS.md"),
            link("linked", "agents"),
        ];
        let index = symlink_index(links, data).unwrap();
        let document = Document::parse("`src/gone.py`");
        let report = check(&index, &document, &target("local", "agents/AGENTS.md"));
        assert_eq!(report.findings.len(), count, "{glob}");
    }
}

/// Run the rule on `local/README.md` in a project with `options`, beside files
/// that links can name a fragment in.
fn run_with_options(name: &str, options: &str, readme: &str) -> std::process::Output {
    let fixture = Fixture::new(name);
    let inputs = std::fs::read_to_string(fixture.0.join("references.json"))
        .unwrap()
        .replace(
            r#""root":"local","#,
            &format!(r#""root":"local",{options},"#),
        );
    std::fs::write(fixture.0.join("references.json"), inputs).unwrap();
    let root = fixture.0.join("local");
    for (path, text) in [
        (
            "target.md",
            "# Existing heading\n\n## Setup\n\n## Setup\n\n# Café\n\n<a id=\"MixedCase\"></a>\n",
        ),
        ("lib.rs", "one\ntwo\nthree\n"),
        ("data.csv", "a,b\n1,2\n"),
        ("page.mdx", "# Heading\n"),
        ("notes.md", "Text[^1]\n\n[^1]: Note\n"),
        ("bad.md", "---\na: [\n---\n\n# Heading\n"),
    ] {
        std::fs::write(root.join(path), text).unwrap();
    }
    std::fs::write(root.join("binary.md"), [0xff]).unwrap();
    fixture.run(readme, &[])
}

fn run_with_fragments(name: &str, readme: &str) -> std::process::Output {
    run_with_options(name, r#""heading_anchors":"gfm","line_links":true"#, readme)
}

/// Each option enables only its own kind of fragment.
#[test]
fn fragment_options_are_independent() {
    for (options, heading, line) in [
        (r#""heading_anchors":"gfm""#, 0, 2),
        (r#""line_links":true"#, 2, 0),
        (r#""line_links":false"#, 2, 2),
    ] {
        for (link, code) in [("target.md#setup", heading), ("lib.rs#L1", line)] {
            let output = run_with_options("fragment-options", options, &format!("[x]({link})"));
            assert_eq!(output.status.code(), Some(code), "{options} {link}");
        }
    }
}

#[test]
fn fragments_that_github_resolves_pass() {
    let readme = "# Here\n\n[](#here) [](#Here) [](#top) [](#readme) [](README.md#here)\n\
        [](target.md#existing-heading) [](target.md#EXISTING-heading) [](target.md#setup-1)\n\
        [](target.md#user-content-setup) [](target.md#%63%61%66%C3%A9) [](target.md#café)\n\
        [](target.md#MixedCase) [](target.md#) [](/target.md?x=1#setup)\n\
        [](lib.rs#L1) [](lib.rs#L1-L3) [](lib.rs#L1C2-L3C1) [](target.md?plain=1#L9)\n\
        [](data.csv?plain=1#L2)\n";
    let output = run_with_fragments("fragments-pass", readme);
    let text = String::from_utf8_lossy(&output.stdout);
    let errors = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "{text}{errors}");
}

#[test]
fn fragments_that_name_nothing_are_findings() {
    for (link, message) in [
        (
            "#nope",
            r#"local:README.md has no heading or anchor "nope""#,
        ),
        (
            "target.md#nope",
            r#"local:target.md has no heading or anchor "nope""#,
        ),
        (
            "target.md#setup-2",
            r#"local:target.md has no heading or anchor "setup-2""#,
        ),
        // GitHub ignores line fragments where it renders the file.
        (
            "target.md#L1",
            r#"local:target.md has no heading or anchor "L1"; add ?plain=1"#,
        ),
        ("lib.rs#L4", "local:lib.rs has no L4; its last line is 3"),
        (
            "lib.rs#L2-L4",
            "local:lib.rs has no L2-L4; its last line is 3",
        ),
        ("lib.rs#L0", "local:lib.rs has no L0; its last line is 3"),
    ] {
        let output = run_with_fragments("fragments-missing", &format!("[x]({link})"));
        let text = String::from_utf8_lossy(&output.stdout);
        assert_eq!(output.status.code(), Some(1), "{link}: {text}");
        assert!(
            text.contains(&format!("reference fragment does not exist: {message}")),
            "{link}: {text}"
        );
    }
    let output = run_with_fragments("fragments-missing", "[x](absent.md#nope)");
    assert!(
        String::from_utf8_lossy(&output.stdout)
            .contains("reference target does not exist: local:absent.md")
    );
}

#[test]
fn fragments_that_cannot_be_checked_are_execution_failures() {
    for (link, message) in [
        ("lib.rs#main", "isn't rendered Markdown"),
        ("lib.rs#l1", "isn't rendered Markdown"),
        ("page.mdx#heading", "isn't rendered Markdown"),
        ("data.csv#L1", "GitHub renders local:data.csv"),
        ("bad.md#heading", "invalid front matter"),
        ("binary.md#heading", "can't read local:binary.md"),
        ("target.md#%zz", "invalid percent escape"),
        ("target.md#:~:text=Setup", "text fragments aren't checked"),
        ("docs/#heading", "local:docs is a directory"),
        ("notes.md#fn-1", "footnote fragment"),
        ("notes.md#USER-CONTENT-Fn-1", "footnote fragment"),
    ] {
        let output = run_with_fragments("fragments-unavailable", &format!("[x]({link})"));
        let text = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(2), "{link}: {text}");
        assert!(text.contains(message), "{link}: {text}");
    }
}

#[test]
fn fragments_need_content() {
    let mut data = inventory();
    data.projects[0].heading_anchors = Some(HeadingAnchors::Gfm);
    let index = ReferenceIndex::new(data).unwrap();
    let from = target("local", "README.md");
    let link = |destination: &str| ReferenceKind::File(destination.into());
    assert!(matches!(
        index.resolve(&link("#here"), &from),
        Resolution::Unavailable(reason) if reason.contains("supplies no content")
    ));
    // The document in hand needs no source.
    let document = index.within(&from, "# Here");
    assert_eq!(
        document.resolve(&link("#here"), &from),
        Resolution::Resolved(from.clone())
    );
    assert!(matches!(
        document.resolve(&link("#there"), &from),
        Resolution::MissingFragment(_)
    ));
}

/// Each reference that `pattern` finds, as source text.
fn matches<'a>(document: &Document<'a>, pattern: &str, code: CodeText) -> Vec<&'a str> {
    ReferencePattern::paths("file", pattern, code, PathBase::Project)
        .unwrap()
        .extract(document)
        .into_iter()
        .map(|reference| document.source_text(reference.span).unwrap())
        .collect()
}

const SCRIPTS: &str = r"(?P<id>scripts/[\w./-]+)";

const BLOCKS: CodeText = CodeText {
    inline: false,
    blocks: true,
};

#[test]
fn code_blocks_keep_exact_source_positions() {
    for (source, expected) in [
        ("```sh\nsh scripts/a.sh\n```", vec!["scripts/a.sh"]),
        (
            "~~~\ncafé scripts/a.sh scripts/é.sh\r\nscripts/b.sh\r\n~~~\r\n",
            vec!["scripts/a.sh", "scripts/é.sh", "scripts/b.sh"],
        ),
        (
            "- Run:\n\n  ```sh\n  sh scripts/a.sh\n\n    scripts/b.sh\n  ```\n",
            vec!["scripts/a.sh", "scripts/b.sh"],
        ),
        (
            "> - ```sh\n>   sh scripts/a.sh\n>   scripts/b.sh\n>   ```\n",
            vec!["scripts/a.sh", "scripts/b.sh"],
        ),
        ("```\n\tscripts/a.sh\n```", vec!["scripts/a.sh"]),
        ("-\t```\n\tscripts/a.sh\n\t```", vec!["scripts/a.sh"]),
        // An unclosed block ends with the file.
        ("```\nscripts/a.sh", vec!["scripts/a.sh"]),
        ("```\n```\n\n```\n\n```", vec![]),
        // The fence and its info string aren't content.
        ("```sh scripts/info.sh\ntrue\n```", vec![]),
        // Without `inline`, only blocks are code that counts.
        ("`scripts/inline.sh`", vec![]),
    ] {
        for document in [
            Document::parse(source),
            Document::parse_mdx(source).unwrap(),
        ] {
            let syntax = document.syntax();
            assert_eq!(
                matches(&document, SCRIPTS, BLOCKS),
                expected,
                "{syntax:?} {source:?}"
            );
            let inline = CodeText {
                inline: true,
                blocks: false,
            };
            let found = matches(&document, SCRIPTS, inline);
            assert_eq!(
                found.is_empty(),
                !source.starts_with('`') || source.starts_with("``")
            );
        }
    }
    // Only Markdown has indented code.
    let source =
        "Run:\r\n\r\n    sh scripts/a.sh\r\n\r\n\t\tscripts/b.sh\r\n\r\n>     scripts/c.sh\n";
    assert_eq!(
        matches(&Document::parse(source), SCRIPTS, BLOCKS),
        ["scripts/a.sh", "scripts/b.sh", "scripts/c.sh"]
    );
}

#[test]
fn a_code_block_pattern_sees_one_line_without_its_ending() {
    let whole_line = r"^(?:\$ )?(?P<id>[\w/]+\.sh)$";
    let source = "> ```\r\n> $ a/b.sh\r\n> c/d.sh --help\r\n> ```\r\n";
    for document in [
        Document::parse(source),
        Document::parse_mdx(source).unwrap(),
    ] {
        assert_eq!(matches(&document, whole_line, BLOCKS), ["a/b.sh"]);
        assert_eq!(
            matches(&document, r"(?s)b\.sh(?P<id>.+)d\.sh", BLOCKS),
            [""; 0]
        );
    }
}

#[test]
fn code_blocks_inside_mdx_components_are_read() {
    let source = "<Tabs>\n  <Tab>\n    ```sh\n    sh scripts/a.sh\n    ```\n  </Tab>\n</Tabs>\n";
    let document = Document::parse_mdx(source).unwrap();
    assert_eq!(matches(&document, SCRIPTS, BLOCKS), ["scripts/a.sh"]);
}

#[test]
fn mdx_javascript_comments_hold_references() {
    let source = "{/* ADR-0001 ADR-9991 */}\n\n\
        // ADR-9992 is text\n\n\
        import a from 'ADR-8888'\n// See [guide](gone.md) and\n// é ADR-9993.\nexport const b = 'ADR-8888'\n\n\
        Text {/* ADR-9994 */} {b /* ADR-9995 */}\n\n\
        > {/* one\n> ADR-9996 */}\n\n\
        <Tab title={b /* ADR-8888 */} />\n\n\
        /** ADR-8888 */\n";
    // A JavaScript comment outside of an export block is text in MDX.
    let source = source.replace("/** ADR-8888 */", "Done.");
    let document = Document::parse_mdx(&source).unwrap();
    let index = ReferenceIndex::new(inventory()).unwrap();
    let from = target("local", "README.mdx");
    let report = check(&index, &document, &from);
    let found: Vec<_> = report
        .findings
        .iter()
        .map(|finding| document.source_text(finding.span.clone()).unwrap())
        .collect();
    assert_eq!(
        found,
        [
            "ADR-9991",
            "ADR-9992",
            "[guide](gone.md)",
            "ADR-9993",
            "ADR-9994",
            "ADR-9995",
            "ADR-9996"
        ]
    );
    assert!(report.errors.is_empty(), "{:?}", report.errors);
}

/// The pattern that the how-to guide documents for code blocks.
#[test]
fn documented_script_pattern_finds_each_path_in_a_command() {
    let pattern = r#"(?:^|[\s"'=])(?:\./)?(?P<id>scripts/[A-Za-z0-9_./-]+\.sh)\b"#;
    let source = "```sh\ncp scripts/a.sh ./scripts/b.sh\nsh \"scripts/c.sh\"; scripts/d.sh; other/scripts/e.sh\n```\n";
    let found = matches(&Document::parse(source), pattern, BLOCKS);
    assert_eq!(
        found,
        [
            "scripts/a.sh",
            "scripts/b.sh",
            "scripts/c.sh",
            "scripts/d.sh"
        ]
    );
}

#[test]
fn indented_mdx_comments_hold_references() {
    let source = "<Tabs>\n  <Tab>\n    {/*\n      See ADR-9991 and\n      [guide](gone.md?a&b).\n\n          ADR-9992 in a code block\n    */}\n    \
        {a && <b title=\"a&b\">x &y</b> /* ADR-9993 */}\n  </Tab>\n</Tabs>\n";
    let document = Document::parse_mdx(source).unwrap();
    let index = ReferenceIndex::new(inventory()).unwrap();
    let found: Vec<_> = index
        .extract(&document, &target("local", "README.mdx"))
        .into_iter()
        .map(|reference| document.source_text(reference.span).unwrap())
        .collect();
    assert_eq!(found, ["ADR-9991", "[guide](gone.md?a&b)", "ADR-9993"]);
}

/// The pattern has to match the character before the path, because regular
/// expressions here have no lookbehind.
#[test]
fn a_path_finding_covers_only_the_path() {
    let fixture = Fixture::new("path-span");
    std::fs::write(
        fixture.0.join("references.json"),
        r#"{"projects":[{"name":"local","root":"local","revision":"worktree"}],"reference_types":[{"name":"skill","references":"(?:^|\\s)(?P<id>skills/[a-z/]+\\.md)","paths_from":"project"}]}"#,
    )
    .unwrap();
    let output = fixture.run("see `cat skills/foo/a.md` now", &[]);
    assert_eq!(output.status.code(), Some(1));
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("README.md:1:10: error:"), "{stdout}");
    assert!(stdout.contains("\"skills/foo/a.md\""), "{stdout}");
}

#[test]
fn json_keeps_each_reference_type_at_the_same_missing_path() {
    let fixture = Fixture::new("json-reference-types");
    std::fs::write(
        fixture.0.join("references.json"),
        r#"{
            "projects":[{"name":"local","root":"local","revision":"worktree"}],
            "reference_types":[
                {"name":"repo-file","references":"(?P<id>gone[.]md)","paths_from":"project"},
                {"name":"skill-file","references":"(?P<id>gone[.]md)","paths_from":"document"},
                {"name":"adr","references":"ADR-(?P<id>[0-9]+)","definitions":"^docs/(?P<id>[0-9]+)[.]md$"}
            ]
        }"#,
    )
    .unwrap();
    let output = fixture.run(
        "gone.md ADR-42 [link](other.md)",
        &["--output-format", "json"],
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let findings = report["artifacts"][0]["findings"].as_array().unwrap();
    assert_eq!(findings.len(), 4, "{report}");
    for finding in findings {
        assert_eq!(finding["finding_code"], "missing");
    }
    for finding in &findings[..2] {
        let fragment = &finding["fragments"][0];
        assert_eq!(fragment["excerpt"], "gone.md");
        assert_eq!(fragment["span"], serde_json::json!({"start": 0, "end": 7}));
    }
    assert_eq!(findings[0]["reference_type"], "repo-file");
    assert_eq!(findings[1]["reference_type"], "skill-file");
    assert_eq!(findings[2]["reference_type"], "adr");
    assert!(findings[3].get("reference_type").is_none());
}

#[test]
fn ambiguous_identifier_keeps_its_type_in_sarif() {
    let fixture = Fixture::new("ambiguous-type");
    std::fs::write(
        fixture.0.join("local/docs/decisions/0001-other.md"),
        "other",
    )
    .unwrap();
    let output = fixture.run("ADR-0001", &["--output-format", "sarif"]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let sarif: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let finding = &sarif["runs"][0]["results"][0]["properties"]["finding"];
    assert_eq!(finding["finding_code"], "ambiguous");
    assert_eq!(finding["reference_type"], "adr");
}

#[test]
fn an_identifier_keeps_its_whole_match() {
    let source = "See platform:ADR-0009.";
    let index = ReferenceIndex::new(inventory()).unwrap();
    let document = Document::parse(source);
    let found = index.extract(&document, &target("local", "README.md"));
    assert_eq!(
        document.source_text(found[0].span.clone()),
        Some("platform:ADR-0009")
    );
}

/// Check one code file in the `local` project.
fn run_code(name: &str, file: &str, source: &str, extra: &[&str]) -> (Option<i32>, String) {
    let fixture = Fixture::new(name);
    std::fs::write(fixture.0.join("local").join(file), source).unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .arg("check")
        .current_dir(&fixture.0)
        .args(["--project", "references.json", "--config", "rules.json"])
        .args(extra)
        .arg(format!("local/{file}"))
        .output()
        .unwrap();
    let text = [output.stdout, output.stderr].concat();
    (output.status.code(), String::from_utf8(text).unwrap())
}

#[test]
fn jsdoc_brackets_are_not_links() {
    let source = "/** @param {string[]} a\n * @param {number} [b=1] items[0] first */\n\
        function f(a, b) {}\n/** Uses string[] and ADR-9999. */\nfunction g() {}\n\
        // See [guide](gone.md).\n";
    for file in ["a.js", "a.ts", "a.tsx"] {
        let (code, text) = run_code("jsdoc", file, source, &[]);
        assert_eq!(code, Some(1), "{text}");
        assert!(text.contains(&format!("{file}:4:23: error:")), "{text}");
        assert!(text.contains(&format!("{file}:6:8: error:")), "{text}");
    }
    // A documentation generator can publish the comment elsewhere.
    let (code, text) = run_code("jsdoc-link", "a.js", "/** See [guide](guide.md). */\n", &[]);
    assert_eq!(code, Some(2), "{text}");
}

#[test]
fn a_rustdoc_shortcut_fails_at_its_position() {
    let source = "/// Reads a value.\n///\n/// Café [`Missing`] and [Other].\nfn f() {}\n";
    for (file, extra) in [("lib.rs", &[][..]), ("lib.inc", &["--format", "rust"])] {
        let (code, text) = run_code("rustdoc", file, source, extra);
        assert_eq!(code, Some(2), "{text}");
        assert!(text.contains(&format!("{file}:3:11: ")), "{text}");
        assert!(
            text.contains("documentation shortcuts require a language-aware resolver"),
            "{text}"
        );
    }
}

#[test]
fn published_routes_use_the_longest_mount_and_require_unique_pages() {
    use omnicaliber_core::references::SiteRoute;
    let mut data = inventory();
    let route = |prefix: &str, source: &str| SiteRoute {
        prefix: prefix.into(),
        source: source.into(),
        extensions: vec!["md".into()],
        landing_page: None,
    };
    data.projects[0].site_routes = vec![route("/site/", "pages"), route("/site/api/", "api")];
    for path in [
        "pages/index.md",
        "pages/start.md",
        "pages/help/index.md",
        "pages/api/start.md",
        "api/start.md",
        "pages/both.md",
        "pages/both/index.md",
        "pages/empty/other.md",
        "site/empty/other.md",
        "site/file.md",
        "site-old/start",
    ] {
        data.targets.push(target("local", path));
    }
    let from = target("local", "README.md");
    let resolve = |index: &ReferenceIndex, path: &str| {
        index.resolve(&ReferenceKind::File(path.into()), &from)
    };
    let index = ReferenceIndex::new(data.clone()).unwrap();
    for (path, source) in [
        ("/site", "pages/index.md"),
        ("/site/", "pages/index.md"),
        ("/site/%73tart/?v=1", "pages/start.md"),
        ("/site/help", "pages/help/index.md"),
        ("/site/api/start/", "api/start.md"),
        ("/site/file.md", "site/file.md"),
        ("/site-old/start", "site-old/start"),
    ] {
        assert_eq!(
            resolve(&index, path),
            Resolution::Resolved(target("local", source))
        );
    }
    for path in [
        "/site/empty/",
        "site/start",
        "/site/../start",
        "/site/%2e%2e/start",
    ] {
        assert!(
            matches!(resolve(&index, path), Resolution::Missing(_)),
            "{path}"
        );
    }
    assert_eq!(
        resolve(&index, "/site/both#heading"),
        Resolution::Ambiguous(vec![
            target("local", "pages/both.md"),
            target("local", "pages/both/index.md")
        ])
    );
    data.projects[0].complete = false;
    let incomplete = ReferenceIndex::new(data.clone()).unwrap();
    for path in ["/site/both", "/site/start", "/site/absent"] {
        assert!(matches!(
            resolve(&incomplete, path),
            Resolution::Unavailable(_)
        ));
    }
    for invalid in [
        route("/site/", "elsewhere"),
        route("site/", "."),
        route("/bad/../", "."),
        route("/ok/", "../outside"),
    ] {
        let mut bad = data.clone();
        bad.projects[0].site_routes.push(invalid);
        assert!(ReferenceIndex::new(bad).is_err());
    }
}

#[test]
fn published_links_report_missing_pages_and_headings_at_the_link() {
    let options = r#""heading_anchors":"gfm","site_routes":[{"prefix":"/docs/","source":"."}]"#;
    let output = run_with_options(
        "site-routes",
        options,
        "[good](/docs/target/#existing-heading) [file](target.md)\n\nSee [bad](/docs/target#absent)\n\n[broken](/docs/missing/)\n",
    );
    let text = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(1), "{text}");
    assert_eq!(
        text.matches("error: omnicaliber/references-exist").count(),
        2,
        "{text}"
    );
    assert!(
        text.contains("README.md:3:5:") && text.contains("target.md has no heading or anchor"),
        "{text}"
    );
    assert!(
        text.contains("README.md:5:1:") && text.contains("local:/docs/missing/"),
        "{text}"
    );
}

#[test]
fn published_unavailable_page_still_records_every_route_dependency() {
    use omnicaliber_core::references::{SiteRoute, TargetSource};
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Default)]
    struct Reads(Arc<Mutex<Vec<String>>>);
    impl TargetSource for Reads {
        fn looked_up(&self, _: &str, path: &str) {
            self.0.lock().unwrap().push(path.into());
        }

        fn read(&self, _: &ArtifactRef) -> Result<String, String> {
            Err("no content".into())
        }
    }

    let mut data = inventory();
    data.projects[0].site_routes.push(SiteRoute {
        prefix: "/".into(),
        source: "pages".into(),
        extensions: vec!["md".into(), "mdx".into()],
        landing_page: None,
    });
    data.symlinks.push(unfollowed("pages/guide.md", false));
    data.targets.push(target("local", "pages/guide/index.md"));
    let reads = Reads::default();
    let index = ReferenceIndex::new(data)
        .unwrap()
        .with_source(Box::new(reads.clone()));
    let result = index.resolve(
        &ReferenceKind::File("/guide/".into()),
        &target("local", "README.md"),
    );
    assert!(matches!(result, Resolution::Unavailable(_)));
    let paths = reads.0.lock().unwrap();
    for path in [
        "pages/guide.md",
        "pages/guide/index.md",
        "pages/guide.mdx",
        "pages/guide/index.mdx",
    ] {
        assert!(paths.iter().any(|seen| seen == path), "{paths:?}");
    }
}

fn write_link_targets(root: &std::path::Path) {
    for file in [
        "adr/0001-storage.md",
        "adr/0002-api.md",
        "specs/A01-format.md",
    ] {
        let path = root.join("docs").join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "# Scope\n").unwrap();
    }
    let mut inputs: serde_json::Value =
        serde_json::from_str(include_str!("../../examples/docs/spec-driven/project.json")).unwrap();
    inputs["projects"][0]["heading_anchors"] = "gfm".into();
    std::fs::write(root.join("project.json"), inputs.to_string()).unwrap();
}

#[tokio::test]
async fn link_identity_checks_each_local_caption_against_its_own_target() {
    let fixture = Fixture::new("link-identity");
    let root = fixture.0.join("local");
    write_link_targets(&root);
    let config = include_str!("../../examples/docs/spec-driven/link-rules.json");
    let rule = "omnicaliber/link-text-matches-destination";
    let mut off: serde_json::Value = serde_json::from_str(config).unwrap();
    off["rules"].as_object_mut().unwrap().remove(rule);
    std::fs::write(root.join("rules.json"), off.to_string()).unwrap();
    let run = async |text: &str, format: &str| {
        std::fs::write(root.join("docs/guide.md"), text).unwrap();
        let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"));
        command.current_dir(&root).kill_on_drop(true).args([
            "check",
            "--no-env-file",
            "--no-cache",
            "--config",
            "rules.json",
            "--output-format",
            format,
            "docs/guide.md",
        ]);
        tokio::time::timeout(std::time::Duration::from_secs(15), command.output())
            .await
            .unwrap_or_else(|_| panic!("link identity check timed out for {text}"))
            .unwrap()
    };
    let wrong = "[ADR-0001](adr/0002-api.md)";
    let disabled = run(wrong, "text").await;
    assert!(disabled.status.success(), "{disabled:?}");
    std::fs::write(root.join("rules.json"), config).unwrap();
    let output = run(wrong, "text").await;
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let text = String::from_utf8(output.stdout).unwrap();
    for part in [
        "guide.md:1:1",
        "names 0001",
        "defines 0002",
        "related file docs/adr/0002-api.md",
    ] {
        assert!(text.contains(part), "{text}");
    }
    let clean = run(
        concat!(
            "[ADR-0002](adr/0002-api.md) [ADR-0001](adr/0001-storage.md) ",
            "[REQ-A01](specs/A01-format.md) [details](adr/0002-api.md) ",
            "[REQ-X99](https://example.org/archive) ![REQ-X99](adr/0001-storage.md) ",
            "[![ADR-0001](adr/0001-storage.md)](adr/0002-api.md) ",
            "[ADR-0002![REQ-X99](adr/0001-storage.md)](adr/0002-api.md) ",
            "[REQ-A![badge](adr/0001-storage.md)1](adr/0002-api.md)"
        ),
        "text",
    )
    .await;
    assert!(clean.status.success(), "{clean:?}");
    let output = run(
        concat!(
            "ADR-0001 [**ADR-0002**][api] [ADR-0001 and ADR-0002][api] ",
            "[ADR-0001![badge](adr/0001-storage.md)](specs/A01-format.md) [REQ-a01](specs/A01-format.md) ",
            "[REQ-A1](specs/A01-format.md) [ADR-9999](gone.md)\n\n",
            "[api]: ../docs/adr/0002-api.md#scope"
        ),
        "json",
    )
    .await;
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let findings = report["artifacts"][0]["findings"].as_array().unwrap();
    let codes: Vec<_> = findings
        .iter()
        .map(|f| f["finding_code"].as_str().unwrap())
        .collect();
    assert_eq!(
        codes,
        [
            "id-mismatch",
            "wrong-destination",
            "id-mismatch",
            "id-mismatch",
            "missing",
            "missing"
        ],
        "{report}"
    );
    assert_eq!(
        findings[0]["fragments"][0]["excerpt"],
        "[ADR-0001 and ADR-0002][api]"
    );
    assert_eq!(findings[2]["reference_type"], "requirement");
    let output = run(
        "[ADR-0001](adr/0002-api.md) [ADR-0001](%ZZ) [ADR-9998](https://example.org/archive)",
        "text",
    )
    .await;
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    let text = String::from_utf8(output.stdout).unwrap();
    assert_eq!(text.matches(rule).count(), 1, "{text}");
    assert!(text.contains("local:adr:9998"), "{text}");
}

#[test]
fn published_posts_use_the_declared_landing_page_and_all_extensions() {
    let mut data = inventory();
    data.projects[0].site_routes = serde_json::from_str(r#"[{"prefix":"/posts/","source":"blog","extensions":["md","mdx"],"landing_page":"pages/posts.astro"}]"#).unwrap();
    for path in [
        "pages/posts.astro",
        "blog/index.md",
        "blog/post.mdx",
        "blog/other.md",
        "blog/other/index.mdx",
    ] {
        data.targets.push(target("local", path));
    }
    let index = ReferenceIndex::new(data.clone()).unwrap();
    let resolve = |path: &str| {
        index.resolve(
            &ReferenceKind::File(path.into()),
            &target("local", "README.md"),
        )
    };
    assert_eq!(
        resolve("/posts"),
        Resolution::Resolved(target("local", "pages/posts.astro"))
    );
    assert_eq!(
        resolve("/posts/post/"),
        Resolution::Resolved(target("local", "blog/post.mdx"))
    );
    assert!(matches!(resolve("/posts/other"), Resolution::Ambiguous(_)));
    assert!(matches!(resolve("/posts/missing"), Resolution::Missing(_)));
    data.projects[0].site_routes[0].landing_page = Some("../escape".into());
    assert!(ReferenceIndex::new(data.clone()).is_err());
    data.projects[0].site_routes[0].landing_page = None;
    data.projects[0].site_routes[0].extensions.clear();
    assert!(ReferenceIndex::new(data).is_err());
}
