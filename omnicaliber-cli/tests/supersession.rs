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
        std::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .current_dir(&self.0)
            .args(["--no-env-file", "--config", "omnicaliber.json"])
            .args(inputs)
            .arg("--")
            .args(files)
            .output()
            .unwrap()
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
    fixture.write("README.md", "See [third](docs/decisions/0003-third.md).\n");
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
            r#""rules": {"omnicaliber/unused-suppression": {"enabled": true}, "#,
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
            "supersession value \"0099\" names no record",
        ),
        (
            "list",
            "superseded_by: [0003]\n",
            "must be a string or number",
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
    let output = fixture.check(&["README.md"]);
    assert_eq!(output.status.code(), Some(2), "{}", text(&output));
    assert!(text(&output).contains("symlinks are unsupported"));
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
