//! Reference resolution contracts and CLI behavior.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
use omnicaliber_core::{
    artifacts::markdown::Document,
    references::{
        ArtifactRef, Inventory, ReferenceIndex, ReferenceKind, ReferenceResolver, ReferenceType,
        Resolution, Scope,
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
        definitions: r"^docs/decisions/(?P<id>[0-9]{4})-[^/]+\.md$".into(),
        inline_code: true,
    }
}
fn inventory() -> Inventory {
    Inventory {
        projects: vec![
            Scope {
                name: "local".into(),
                complete: true,
            },
            Scope {
                name: "platform".into(),
                complete: true,
            },
        ],
        targets: vec![
            target("local", "README.md"),
            target("local", "docs/decisions/0001-storage.md"),
            target("platform", "docs/decisions/0002-api.md"),
            target("local", "images/café logo.png"),
        ],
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
        &index.extract(document),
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
        .extract(&document)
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
            .extract(&document)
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
    assert_eq!(index.extract(&document).len(), 2);
}

#[test]
fn custom_reference_types_work_without_adr_assumptions() {
    let mut data = inventory();
    data.reference_types = vec![ReferenceType {
        name: "requirement".into(),
        references: r"REQ-(?P<id>[a-z]+)".into(),
        definitions: r"^requirements/(?P<id>[a-z]+)\.md$".into(),
        inline_code: true,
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
    data.reference_types[0].definitions = "no-capture".into();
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
        r#"{"rules":{"omnicaliber/references-exist":{},"omnicaliber/unused-suppression":{}}}"#,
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
        .current_dir(&fixture.0)
        .args(["--project", "references.json", "--config", "rules.json"])
        .arg("page.html")
        .output()
        .unwrap();
    assert_eq!(html.status.code(), Some(0));
    assert!(
        String::from_utf8(html.stderr)
            .unwrap()
            .contains("skipped omnicaliber/references-exist: does not support HTML")
    );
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
        },
        Reference {
            kind: symbol("0002", None),
            span: 4..5,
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
    assert_eq!(report.findings[0].finding_code, Some("missing"));
    assert_eq!(report.errors.len(), 1);
}

#[test]
fn rule_defines_its_pattern_and_resolver_without_a_file_index() {
    use omnicaliber_core::references::ReferencePattern;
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
    let pattern = ReferencePattern::new("ticket", r"TICKET-(?P<id>[0-9]+)", true).unwrap();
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
    let report = check(&index, &document, &target("local", "README.md"));
    assert_eq!(index.extract(&document).len(), 1);
    assert_eq!(report.findings.len(), 1);
    assert!(report.findings[0].message.contains("absent.md"));
}
