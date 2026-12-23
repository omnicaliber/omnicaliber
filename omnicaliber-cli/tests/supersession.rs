//! `omnicaliber/stale-adr-reference` over project inputs: typed records,
//! front-matter supersession, and natively extracted references.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
use std::{
    fs,
    path::{Path, PathBuf},
    process::Output,
};

const CONFIG: &str = r#"{
  "rules": {"omnicaliber/stale-adr-reference": {"enabled": true}},
  "overrides": [
    {"files": ["docs/decisions/**"], "rules": {"omnicaliber/stale-adr-reference": {"enabled": false}}}
  ],
  "facets": {
    "genre": {
      "signals": [
        {"type": "genre/adr@1", "paths": ["docs/decisions/[0-9][0-9][0-9][0-9]-*.md"], "front_matter": ["adr"]}
      ]
    }
  }
}"#;

const PROJECT: &str = r#"{
  "projects": [{"name": "local", "root": ".", "revision": "working-tree", "gitignore": true}],
  "reference_types": [
    {"name": "adr", "references": "\\bADR-(?P<id>[0-9]{4})\\b", "definitions": "^docs/decisions/(?P<id>[0-9]{4})-[^/]+\\.md$"}
  ],
  "supersession": {"type": "genre/adr@1", "field": "superseded_by", "reference_type": "adr"}
}"#;

struct Fixture(PathBuf);

impl Fixture {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!(
            "omnicaliber-supersession-{name}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let fixture = Self(root);
        fixture.write("omnicaliber.json", CONFIG);
        fixture.write("project.json", PROJECT);
        fixture.adr("0001-first.md", "status: superseded\nsuperseded_by: 0002\n");
        fixture.adr(
            "0002-second.md",
            "status: superseded\nsuperseded_by: \"0003\"\n",
        );
        fixture.adr("0003-third.md", "status: accepted\n");
        // Partial supersession stays in prose and creates no edge.
        fixture.adr("0004-partial.md", "status: accepted\n");
        fixture
    }

    fn write(&self, path: &str, source: &str) {
        let path = self.0.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, source).unwrap();
    }

    fn adr(&self, name: &str, front_matter: &str) {
        self.write(
            &format!("docs/decisions/{name}"),
            &format!("---\n{front_matter}---\n\n# Decision\n"),
        );
    }

    fn run(&self, inputs: &[&str], files: &[&str]) -> Output {
        let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"));
        command
            .kill_on_drop(true)
            .arg("check")
            .current_dir(&self.0)
            .args(["--no-env-file", "--config", "omnicaliber.json"])
            .args(inputs)
            .arg("--")
            .args(files);
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                tokio::time::timeout(std::time::Duration::from_secs(20), command.output())
                    .await
                    .unwrap_or_else(|_| panic!("supersession check timed out for {files:?}"))
                    .unwrap()
            })
    }

    fn check(&self, files: &[&str]) -> Output {
        self.run(&["--project", "project.json"], files)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

#[test]
fn references_to_superseded_records_name_the_chain_head() {
    let fixture = Fixture::new("stale");
    fixture.write(
        "README.md",
        "\
Inline [first](docs/decisions/0001-first.md) and [section](docs/decisions/0001-first.md#context).
Reference-style [second][second] and symbolic ADR-0002.
Current [third](docs/decisions/0003-third.md), partial [fourth](docs/decisions/0004-partial.md).

```markdown
[fenced](docs/decisions/0001-first.md)
```

[second]: docs/decisions/0002-second.md
",
    );
    let output = fixture.check(&["README.md"]);
    assert_eq!(output.status.code(), Some(1), "{}", text(&output));
    let diagnostics = stdout(&output);
    let first = "reference to superseded docs/decisions/0001-first.md; current is docs/decisions/0003-third.md";
    let second = "reference to superseded docs/decisions/0002-second.md; current is docs/decisions/0003-third.md";
    assert_eq!(diagnostics.matches(first).count(), 2, "{diagnostics}");
    assert_eq!(diagnostics.matches(second).count(), 2, "{diagnostics}");
    assert_eq!(
        diagnostics
            .matches("omnicaliber/stale-adr-reference")
            .count(),
        4,
        "{diagnostics}"
    );
    assert!(diagnostics.contains("README.md:1:8"), "{diagnostics}");
}

#[test]
fn current_references_and_excluded_records_pass() {
    let fixture = Fixture::new("clean");
    fixture.write(
        "README.md",
        "See [third](docs/decisions/0003-third.md) and [all](docs/decisions).\n",
    );
    fixture.write(
        "docs/decisions/README.md",
        "- [first](0001-first.md)\n- [second](0002-second.md)\n",
    );
    let output = fixture.check(&["README.md", "docs/decisions/README.md"]);
    assert_eq!(output.status.code(), Some(0), "{}", text(&output));
}

#[test]
fn suppressed_findings_count_as_used_directives() {
    let fixture = Fixture::new("suppressed");
    fixture.write(
        "README.md",
        "<!-- omnicaliber-disable-next-line omnicaliber/stale-adr-reference -->\nSee [first](docs/decisions/0001-first.md).\n",
    );
    fixture.write(
        "omnicaliber.json",
        &CONFIG.replace(
            r#""rules": {"#,
            r#""rules": {"omnicaliber/suppression-reason": {"enabled": false}, "#,
        ),
    );
    let output = fixture.check(&["README.md"]);
    assert_eq!(output.status.code(), Some(0), "{}", text(&output));
    fixture.write("README.md", "<!-- omnicaliber-disable-next-line omnicaliber/stale-adr-reference -->\nSee [third](docs/decisions/0003-third.md).\n");
    let output = fixture.check(&["README.md"]);
    assert_eq!(output.status.code(), Some(1), "{}", text(&output));
    assert!(stdout(&output).contains("omnicaliber/unused-suppression"));
}

#[test]
fn front_matter_type_declares_records_outside_the_decisions_directory() {
    let fixture = Fixture::new("declared");
    fixture.write(
        "notes/old.md",
        "---\ntype: adr\nsuperseded_by: \"0003\"\n---\n\n# Old\n",
    );
    fixture.write("README.md", "See [old](notes/old.md).\n");
    let output = fixture.check(&["README.md"]);
    assert_eq!(output.status.code(), Some(1), "{}", text(&output));
    assert!(
        stdout(&output).contains(
            "reference to superseded notes/old.md; current is docs/decisions/0003-third.md"
        )
    );
}

#[test]
fn unresolvable_replacements_are_errors_for_references_that_reach_them() {
    for (name, front_matter, message) in [
        (
            "missing",
            "superseded_by: 0099\n",
            "supersession value 0099 names no record",
        ),
        (
            "quoted-unpadded",
            "superseded_by: \"3\"\n",
            "supersession value \"3\" names no record",
        ),
        (
            "quoted-unpadded-item",
            "superseded_by: [\"3\"]\n",
            "supersession value \"3\" names no record",
        ),
        (
            "hexadecimal",
            "superseded_by: 0x3\n",
            "supersession value \"0x3\" names no record",
        ),
        (
            "null",
            "superseded_by:\n",
            "must be a string, a whole number",
        ),
        (
            "nested-list",
            "superseded_by: [[3]]\n",
            "must be a string, a whole number",
        ),
        (
            "empty-list",
            "superseded_by: []\n",
            "front-matter field superseded_by is an empty list",
        ),
        (
            "several",
            "superseded_by: [2, 3]\n",
            "lists 2 records, but only one replacement is supported",
        ),
        ("invalid", "superseded_by: [\n", "invalid front matter"),
    ] {
        let fixture = Fixture::new(name);
        fixture.adr("0004-partial.md", front_matter);
        fixture.write(
            "README.md",
            "See [fourth](docs/decisions/0004-partial.md) and [first](docs/decisions/0001-first.md).\n",
        );
        fixture.write("CURRENT.md", "See [third](docs/decisions/0003-third.md).\n");
        let output = fixture.check(&["README.md"]);
        assert_eq!(output.status.code(), Some(2), "{name}: {}", text(&output));
        let combined = text(&output);
        assert!(combined.contains(message), "{name}: {combined}");
        // Other references still report.
        assert!(
            combined.contains("0001-first.md; current is"),
            "{name}: {combined}"
        );
        // A document that never reaches the broken record is unaffected.
        let output = fixture.check(&["CURRENT.md"]);
        assert_eq!(output.status.code(), Some(0), "{name}: {}", text(&output));
    }
}

#[test]
fn a_replacement_can_be_a_string_a_number_or_a_list_with_one_item() {
    let fixture = Fixture::new("forms");
    fixture.adr("0008-eighth.md", "status: accepted\n");
    fixture.write("README.md", "See ADR-0004.\n");
    for (value, current) in [
        ("\"0003\"", "0003-third.md"),
        ("0003", "0003-third.md"),
        ("3", "0003-third.md"),
        ("00003", "0003-third.md"),
        ("8", "0008-eighth.md"),
        ("0008", "0008-eighth.md"),
        ("[\"0003\"]", "0003-third.md"),
        ("[0003]", "0003-third.md"),
        ("[3]", "0003-third.md"),
        ("\n  - 3", "0003-third.md"),
    ] {
        fixture.adr("0004-partial.md", &format!("superseded_by: {value}\n"));
        let output = fixture.check(&["README.md"]);
        assert_eq!(output.status.code(), Some(1), "{value}: {}", text(&output));
        assert!(
            stdout(&output).contains(&format!("current is docs/decisions/{current}")),
            "{value}: {}",
            text(&output)
        );
    }
}

/// Quotation marks select one of two IDs that are the same number.
#[test]
fn a_number_that_names_several_records_is_ambiguous() {
    let fixture = Fixture::new("ambiguous-number");
    fixture.write("project.json", &PROJECT.replace("[0-9]{4}", "[0-9]+"));
    fixture.write(
        "docs/decisions/3-short.md",
        "---\ntype: adr\n---\n\n# Short\n",
    );
    fixture.write("README.md", "See ADR-0004.\n");
    for value in ["3", "0003", "[3]"] {
        fixture.adr("0004-partial.md", &format!("superseded_by: {value}\n"));
        let output = fixture.check(&["README.md"]);
        assert_eq!(output.status.code(), Some(2), "{value}: {}", text(&output));
        assert!(
            text(&output).contains(
                "is ambiguous: it names docs/decisions/0003-third.md, docs/decisions/3-short.md"
            ),
            "{value}: {}",
            text(&output)
        );
    }
    for (value, current) in [("\"3\"", "3-short.md"), ("\"0003\"", "0003-third.md")] {
        fixture.adr("0004-partial.md", &format!("superseded_by: {value}\n"));
        let output = fixture.check(&["README.md"]);
        assert_eq!(output.status.code(), Some(1), "{value}: {}", text(&output));
        assert!(stdout(&output).contains(&format!("current is docs/decisions/{current}")));
    }
}

/// A symlink that can't be followed could be the record that a number names.
#[cfg(unix)]
#[test]
fn a_number_does_not_resolve_past_a_broken_symlink() {
    let fixture = Fixture::new("broken-number");
    fixture.write("project.json", &PROJECT.replace("[0-9]{4}", "[0-9]+"));
    std::os::unix::fs::symlink("gone.md", fixture.path().join("docs/decisions/3-gone.md")).unwrap();
    fixture.adr("0004-partial.md", "superseded_by: 0003\n");
    fixture.write("README.md", "See ADR-0004.\n");
    let output = fixture.check(&["README.md"]);
    assert_eq!(output.status.code(), Some(2), "{}", text(&output));
    assert!(
        text(&output).contains("supersession value 0003 cannot be resolved"),
        "{}",
        text(&output)
    );
}

#[test]
fn a_supersession_cycle_is_a_malformed_chain() {
    let fixture = Fixture::new("cycle");
    fixture.adr("0003-third.md", "status: superseded\nsuperseded_by: 0001\n");
    fixture.write("README.md", "See [third](docs/decisions/0003-third.md).\n");
    let output = fixture.check(&["README.md"]);
    assert_eq!(output.status.code(), Some(1), "{}", text(&output));
    assert!(
        stdout(&output).contains("reference points into a malformed supersession chain"),
        "{}",
        text(&output)
    );
}

#[test]
fn missing_project_context_fails_instead_of_passing() {
    let fixture = Fixture::new("context");
    fixture.write("README.md", "See [first](docs/decisions/0001-first.md).\n");
    let output = fixture.run(&[], &["README.md"]);
    assert_eq!(output.status.code(), Some(2), "{}", text(&output));
    assert!(text(&output).contains("project relationships are unavailable"));

    fixture.write(
        "plain.json",
        r#"{"projects": [{"name": "local", "root": ".", "revision": "r"}]}"#,
    );
    let output = fixture.run(&["--project", "plain.json"], &["README.md"]);
    assert_eq!(output.status.code(), Some(2), "{}", text(&output));
    assert!(text(&output).contains("the project inputs declare no supersession"));

    fixture.write(
        "omnicaliber.json",
        r#"{"rules": {"omnicaliber/stale-adr-reference": {"enabled": true}}}"#,
    );
    let output = fixture.check(&["README.md"]);
    assert_eq!(output.status.code(), Some(2), "{}", text(&output));
    assert!(
        text(&output).contains("no deterministic signal assigns genre/adr@1"),
        "{}",
        text(&output)
    );
}

#[test]
fn project_inputs_check_reference_existence_only_when_the_rule_is_selected() {
    let fixture = Fixture::new("existence");
    fixture.write("README.md", "See [gone](docs/missing.md).\n");
    let output = fixture.check(&["README.md"]);
    assert_eq!(output.status.code(), Some(0), "{}", text(&output));
    fixture.write(
        "omnicaliber.json",
        &CONFIG.replace(
            r#""rules": {"omnicaliber/stale-adr-reference": {"enabled": true}},"#,
            r#""rules": {"omnicaliber/stale-adr-reference": {"enabled": true}, "omnicaliber/references-exist": {}},"#,
        ),
    );
    let output = fixture.check(&["README.md"]);
    assert_eq!(output.status.code(), Some(1), "{}", text(&output));
    assert!(stdout(&output).contains("omnicaliber/references-exist"));
}

#[cfg(unix)]
#[test]
fn gitignore_leaves_ignored_symlinks_out_of_the_inventory() {
    let fixture = Fixture::new("gitignore");
    fixture.write("README.md", "See [third](docs/decisions/0003-third.md).\n");
    fixture.write(".gitignore", "/env/\n");
    fs::create_dir_all(fixture.path().join("env")).unwrap();
    std::os::unix::fs::symlink("/usr/bin", fixture.path().join("env/bin")).unwrap();
    let output = fixture.check(&["README.md"]);
    assert_eq!(output.status.code(), Some(0), "{}", text(&output));

    fixture.write(
        "project.json",
        &PROJECT.replace(r#", "gitignore": true"#, ""),
    );
    fixture.write("README.md", "See [x](env/bin/x).\n");
    let output = fixture.check(&["README.md"]);
    assert_eq!(output.status.code(), Some(2), "{}", text(&output));
    assert!(text(&output).contains("local:env/bin is a symlink that leads outside"));
}

/// A symlink is another path to a record, not a second record.
#[cfg(unix)]
#[test]
fn references_through_symlinks_reach_the_record() {
    let fixture = Fixture::new("symlink");
    fixture.write(
        "README.md",
        "See [first](records/0001-first.md), ADR-0001.\n",
    );
    let link = |to, path| std::os::unix::fs::symlink(to, fixture.path().join(path)).unwrap();
    link("docs/decisions", "records");
    link("0001-first.md", "docs/decisions/0001-alias.md");
    let output = fixture.check(&["README.md"]);
    assert_eq!(output.status.code(), Some(1), "{}", text(&output));
    let stale = "reference to superseded docs/decisions/0001-first.md";
    assert_eq!(
        stdout(&output).matches(stale).count(),
        2,
        "{}",
        text(&output)
    );
}

/// A path through symlinks can define a record's identifier, so it also makes the
/// file a record.
#[cfg(unix)]
#[test]
fn paths_through_symlinks_declare_records() {
    let decisions = "docs/decisions";
    for (name, links) in [
        ("linked-directory", &[("../records", decisions)][..]),
        (
            "linked-files",
            &[
                (
                    "../../records/0001-first.md",
                    "docs/decisions/0001-first.md",
                ),
                (
                    "../../records/0002-second.txt",
                    "docs/decisions/0002-second.md",
                ),
            ],
        ),
    ] {
        let fixture = Fixture::new(name);
        fs::remove_dir_all(fixture.path().join(decisions)).unwrap();
        for file in ["0001-first.md", "0002-second.md", "0002-second.txt"] {
            let replaced = if file.starts_with("0001") {
                "superseded_by: \"0002\"\n"
            } else {
                ""
            };
            fixture.write(
                &format!("records/{file}"),
                &format!("---\nstatus: accepted\n{replaced}---\n"),
            );
        }
        if name == "linked-files" {
            fs::create_dir_all(fixture.path().join(decisions)).unwrap();
        }
        for (to, path) in links {
            std::os::unix::fs::symlink(to, fixture.path().join(path)).unwrap();
        }
        fixture.write(
            "README.md",
            "See ADR-0001 and [first](docs/decisions/0001-first.md).\n",
        );
        let output = fixture.check(&["README.md"]);
        assert_eq!(output.status.code(), Some(1), "{name}: {}", text(&output));
        let stale = "reference to superseded records/0001-first.md";
        assert_eq!(
            stdout(&output).matches(stale).count(),
            2,
            "{}",
            text(&output)
        );
    }
}

/// An unreadable Markdown file might be a record, so no reference is known to
/// be current.
#[test]
fn a_markdown_file_that_cannot_be_read_leaves_the_rule_incomplete() {
    let fixture = Fixture::new("unreadable");
    fixture.write("README.md", "See ADR-0001.\n");
    fs::write(fixture.path().join("latin1.md"), b"\xe9\n").unwrap();
    let output = fixture.check(&["README.md"]);
    assert_eq!(output.status.code(), Some(2), "{}", text(&output));
    assert!(
        text(&output).contains("local:latin1.md: "),
        "{}",
        text(&output)
    );
    assert!(!stdout(&output).contains("superseded"), "{}", text(&output));
}

#[test]
fn configured_project_inputs_supply_relationships_without_flags() {
    let fixture = Fixture::new("configured");
    fixture.write(
        "omnicaliber.json",
        &CONFIG.replacen('{', r#"{"project": "project.json","#, 1),
    );
    fixture.write("README.md", "See [first](docs/decisions/0001-first.md).\n");
    let output = fixture.run(&[], &["README.md"]);
    assert_eq!(output.status.code(), Some(1), "{}", text(&output));
    assert!(stdout(&output).contains("reference to superseded docs/decisions/0001-first.md"));
}

#[test]
fn ambiguous_references_to_records_are_errors() {
    let fixture = Fixture::new("ambiguous");
    fixture.adr("0001-copy.md", "status: accepted\n");
    fixture.write("README.md", "See ADR-0001.\n");
    let output = fixture.check(&["README.md"]);
    assert_eq!(output.status.code(), Some(2), "{}", text(&output));
    assert!(
        text(&output).contains("names several targets, including a record"),
        "{}",
        text(&output)
    );
}

#[test]
fn a_superseded_record_may_link_to_itself() {
    let fixture = Fixture::new("self");
    fixture.write(
        "notes/old.md",
        "---\ntype: adr\nsuperseded_by: \"0003\"\n---\n\n# Old\n\nSee [context](#old), [this record](old.md), and [current](../docs/decisions/0003-third.md).\n",
    );
    let output = fixture.check(&["notes/old.md"]);
    assert_eq!(output.status.code(), Some(0), "{}", text(&output));
}

#[test]
fn records_can_be_mdx() {
    let fixture = Fixture::new("mdx");
    fixture.write("omnicaliber.json", &CONFIG.replace("-*.md", "-*.mdx"));
    fixture.write("project.json", &PROJECT.replace("\\\\.md$", "\\\\.mdx$"));
    fixture.adr(
        "0001-first.mdx",
        "type: adr\nsuperseded_by: \"0002\"\nnote: <Tab> {\n",
    );
    fixture.adr("0002-second.mdx", "type: adr\n");
    fixture.write("README.md", "See ADR-0001.\n");
    let output = fixture.check(&["README.md"]);
    assert_eq!(output.status.code(), Some(1), "{}", text(&output));
    assert!(
        stdout(&output).contains("superseded docs/decisions/0001-first.mdx"),
        "{}",
        text(&output)
    );
}

#[test]
fn a_path_in_inline_code_refers_to_the_record_that_it_names() {
    let fixture = Fixture::new("inline-path");
    fixture.write(
        "project.json",
        &PROJECT.replace(
            r#""reference_types": ["#,
            r#""reference_types": [{"name": "file", "references": "^`(?P<id>[^`]+\\.md)`$", "paths_from": "project"},"#,
        ),
    );
    fixture.write(
        "guide.md",
        "See `docs/decisions/0001-first.md` and `docs/decisions/0003-third.md`.\n",
    );
    let output = fixture.check(&["guide.md"]);
    assert_eq!(output.status.code(), Some(1), "{}", text(&output));
    let findings = stdout(&output);
    assert_eq!(findings.matches("reference to superseded").count(), 1);
    assert!(findings.contains("current is docs/decisions/0003-third.md"));
}

#[test]
fn code_blocks_count_but_mdx_comments_do_not() {
    let fixture = Fixture::new("code-blocks");
    fixture.write(
        "project.json",
        &PROJECT.replace(
            r#""reference_types": ["#,
            r#""reference_types": [{"name": "file", "references": "(?P<id>docs/decisions/[0-9a-z-]+\\.md)", "paths_from": "project", "code_blocks": true},"#,
        ),
    );
    for (source, code) in [
        ("```sh\ncat docs/decisions/0001-first.md\n```\n", 1),
        ("{/* docs/decisions/0001-first.md */}\n", 0),
    ] {
        fixture.write("guide.mdx", source);
        let output = fixture.check(&["guide.mdx"]);
        assert_eq!(output.status.code(), Some(code), "{}", text(&output));
    }
}

fn replacements(name: &str) -> Fixture {
    let fixture = Fixture::new(name);
    let mut config: serde_json::Value = serde_json::from_str(CONFIG).unwrap();
    config["rules"]["omnicaliber/valid-adr-replacement"] = serde_json::json!({"enabled": true});
    config["rules"]["omnicaliber/no-em-dash"] = serde_json::json!({"enabled": true});
    fixture.write("omnicaliber.json", &config.to_string());
    fixture
}

#[test]
fn uncited_declarations_use_the_inventory_but_only_selected_files_report() {
    let fixture = replacements("deletion");
    fixture.write("docs/decisions/0003-third.md", "Replaces ADR-0002.\n");
    let full = || fixture.check(&["docs/decisions"]);
    let output = full();
    assert_eq!(output.status.code(), Some(0), "{}", text(&output));
    fs::remove_file(fixture.path().join("docs/decisions/0003-third.md")).unwrap();
    let output = full();
    assert_eq!(output.status.code(), Some(1), "{}", text(&output));
    assert!(
        stdout(&output).contains("0002-second.md:3:16:"),
        "{}",
        text(&output)
    );
    assert!(stdout(&output).contains(r#"supersession value "0003" names no record"#));
    let focused = fixture.check(&["docs/decisions/0001-first.md"]);
    assert_eq!(focused.status.code(), Some(0), "{}", text(&focused));
    fixture.adr(
        "0002-second.md",
        "status: superseded\nsuperseded_by: \"9999\"\n",
    );
    let output = full();
    assert!(
        stdout(&output).contains(r#"supersession value "9999" names no record"#),
        "{}",
        text(&output)
    );
}

#[test]
fn declarations_report_only_cycle_members_and_ambiguous_values() {
    let fixture = replacements("cycle-members");
    fixture.adr("0003-third.md", "superseded_by: 2\n");
    fixture.adr("0004-partial.md", "superseded_by: 4\n");
    fixture.adr("0005-next.md", "superseded_by: 6\n");
    fixture.adr("0006-a.md", "");
    fixture.adr("0006-b.md", "");
    let output = fixture.check(&["docs/decisions"]);
    assert_eq!(output.status.code(), Some(1), "{}", text(&output));
    let findings = stdout(&output);
    assert_eq!(
        findings.matches("supersession cycle").count(),
        3,
        "{findings}"
    );
    assert!(!findings.contains("0001-first.md"), "{findings}");
    assert!(
        findings.contains("is ambiguous")
            && findings.contains("0006-a.md")
            && findings.contains("0006-b.md"),
        "{findings}"
    );
}

#[test]
fn unreadable_inventory_preserves_independent_findings_without_claiming_absence() {
    let fixture = replacements("incomplete");
    fixture.adr("0001-first.md", "superseded_by: 9999\n");
    fixture.write("docs/decisions/0004-partial.md", "A\u{2014}B\n");
    fs::write(fixture.path().join("unreadable.md"), b"\xe9").unwrap();
    let output = fixture.check(&["docs/decisions"]);
    assert_eq!(output.status.code(), Some(2), "{}", text(&output));
    assert!(text(&output).contains("unreadable.md"), "{}", text(&output));
    assert!(
        stdout(&output).contains("omnicaliber/no-em-dash"),
        "{}",
        text(&output)
    );
    assert!(!text(&output).contains("names no record"));
}

#[cfg(unix)]
#[test]
fn unavailable_identifier_does_not_hide_an_independent_invalid_declaration() {
    let fixture = replacements("broken-declaration");
    std::os::unix::fs::symlink(
        "gone.md",
        fixture.path().join("docs/decisions/0005-gone.md"),
    )
    .unwrap();
    fixture.adr("0001-first.md", "superseded_by: 5\n");
    fixture.adr("0002-second.md", "superseded_by: 9999\n");
    let output = fixture.check(&[
        "docs/decisions/0001-first.md",
        "docs/decisions/0002-second.md",
    ]);
    assert_eq!(output.status.code(), Some(2), "{}", text(&output));
    assert!(
        text(&output).contains("5 cannot be resolved"),
        "{}",
        text(&output)
    );
    assert!(
        stdout(&output).contains("9999 names no record"),
        "{}",
        text(&output)
    );
}

#[test]
fn one_bad_field_keeps_each_citation_and_independent_results() {
    let fixture = Fixture::new("citations");
    fixture.adr("0004-partial.md", "superseded_by: 99\n");
    fixture.adr("0005-other.md", "superseded_by: 99\n");
    fixture.write("a.md", "ADR-0005 and ADR-0005.\nADR-0001\n");
    fixture.write("b.md", "ADR-0004 and ADR-0005.\n");
    let files = ["a.md", "b.md"];
    let output = fixture.check(&files);
    assert_eq!(output.status.code(), Some(2), "{}", text(&output));
    let errors = std::str::from_utf8(&output.stderr).unwrap();
    assert_eq!(errors.matches("names no record").count(), 2, "{errors}");
    assert_eq!(errors.matches("superseded_by").count(), 2, "{errors}");
    assert_eq!(errors.matches("cited at").count(), 4, "{errors}");
    assert!(
        errors.contains("directives remain unjudged: a.md"),
        "{errors}"
    );
    let first = errors.find("0005-other.md").unwrap();
    let second = errors.find("0004-partial.md").unwrap();
    assert!(errors.find("b.md: omnicaliber/unused-suppression").unwrap() < first);
    assert!(first < second, "{errors}");
    let group = &errors[first..second];
    assert!(
        group.find("a.md:1:").unwrap() < group.find("b.md:1:").unwrap(),
        "{errors}"
    );
    assert!(stdout(&output).contains("0001-first.md; current is"));
    let output = fixture.run(
        &["--project", "project.json", "--output-format", "json"],
        &files,
    );
    assert_eq!(output.status.code(), Some(2));
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["completion"], "partial");
    assert_eq!(
        report["artifacts"][0]["findings"].as_array().unwrap().len(),
        1
    );
    for file in report["artifacts"].as_array().unwrap() {
        let all = file["failures"].as_array().unwrap();
        assert!(
            all.iter()
                .any(|f| f["extension"] == "omnicaliber/unused-suppression")
        );
        let failures: Vec<_> = all
            .iter()
            .filter(|f| f["extension"] == "omnicaliber/stale-adr-reference")
            .collect();
        assert_eq!(failures.len(), 2);
        assert_eq!(failures[0]["location"]["line"], 1);
        assert_ne!(
            failures[0]["location"]["column"],
            failures[1]["location"]["column"]
        );
    }
}
