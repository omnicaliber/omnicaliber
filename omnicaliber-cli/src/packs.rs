//! Materialize a policy pack as ordinary CLI configuration and project inputs.
mod github;
use clap::Parser;
use serde_json::{Value, json};
use std::{io::Write, path::Path};

const ID: &str = "adr@1";
const CONFIG: &str = "omnicaliber.json";
const PROJECT: &str = "omnicaliber-project.json";

fn examples(action: &str, approval: &str) -> String {
    format!(
        r#"For local JSON and GitHub, review the rules with pack inspect and set DIGEST to source.sha256.
Policy approval never authorizes executable plugins. Use plugin add separately.

Examples (set REPO to https://github.com/OWNER/REPO and TAG to the release tag):
  omnicaliber pack {action} adr@1 --records docs/decisions
  omnicaliber pack {action} ./team.json{approval}
  omnicaliber pack {action} "$REPO" --tag "$TAG"{approval}"#
    )
}

#[derive(clap::Subcommand)]
pub(crate) enum Command {
    /// List bundled policies as JSON.
    List,
    /// Print the effective configuration and check input availability.
    #[command(after_help = examples("inspect", ""))]
    Inspect(Mapping),
    /// Run the selected rules without reading project configuration.
    #[command(after_help = examples("try", r#" --approve "$DIGEST""#))]
    Try {
        #[command(flatten)]
        mapping: Mapping,
        /// For adr@1, list selected headings, excerpts, missing sections and problems.
        #[arg(long)]
        summary: bool,
        /// Show findings and rule coverage as text. Omit for the JSON report.
        /// Conflicts with --summary.
        #[arg(long, conflicts_with = "summary")]
        text: bool,
        /// Print the entire selected section in the summary.
        #[arg(long, requires = "summary")]
        full_excerpts: bool,
    },
    /// Create project files without overwriting existing policy.
    #[command(after_help = examples("init", r#" --approve "$DIGEST""#))]
    Init(Mapping),
}

#[derive(clap::Args)]
pub(crate) struct Mapping {
    /// Bundled adr@1, local .json file or GitHub repository URL.
    id: String,
    /// Select a release by tag. Defaults to the latest stable release.
    #[arg(long, help_heading = "GitHub only")]
    tag: Option<String>,
    /// Match the policy SHA-256. Optional for inspect and try, required for init.
    #[arg(
        long,
        help_heading = "Local JSON and GitHub only",
        value_name = "SHA256"
    )]
    approve: Option<String>,
    /// Directory of numbered decisions. Defaults to docs/decisions.
    #[arg(long, help_heading = "Bundled adr@1 only")]
    records: Option<String>,
    /// Required level-two heading. Repeat to replace the bundled set.
    #[arg(long = "section", help_heading = "Bundled adr@1 only")]
    sections: Vec<String>,
}

fn description() -> Value {
    json!({"id":ID,"author":"OmniCaliber contributors","engine":env!("CARGO_PKG_VERSION"),
        "source":"omnicaliber-cli/src/packs.rs",
        "description":"Check local ADR labels, superseded_by identifiers and decision headings."})
}

struct Snapshot {
    config: Value,
    project: Value,
    files: Vec<String>,
    layer: Value,
    source: Value,
}

fn disable_defaults(rules: &mut Value) -> Result<(), String> {
    for definition in crate::composition::registry()?.definitions() {
        let metadata = definition.metadata();
        if metadata.on_by_default && rules.get(metadata.id()).is_none() {
            rules[metadata.id()] = json!({"enabled":false});
        }
    }
    Ok(())
}

fn decisions(dir: &str, sections: &[String]) -> Result<Snapshot, String> {
    if !dir.split('/').all(|part| {
        !part.is_empty()
            && part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
    }) {
        return Err("--records needs a relative path with letters, digits, hyphens or underscores in each segment".into());
    }
    let records = format!("{dir}/[0-9][0-9][0-9][0-9]-*.md");
    let label = r"\bADR[ -](?P<id>[0-9]{4})\b";
    let destination = format!(r"^{dir}/(?P<id>[0-9]{{4}})-[^/]*\.md$");
    let mut rules = json!({"omnicaliber/link-text-matches-destination":{
        "severity":"error","options":{"patterns":[{"name":"adr","label":label,"destination":destination}]}
    }});
    disable_defaults(&mut rules)?;
    let config = json!({
        "project":PROJECT,"rules":rules,
        "overrides":[{"files":[records],"rules":{
            "omnicaliber/valid-adr-replacement":{"severity":"error"},
            "omnicaliber/required-sections":{"severity":"error","options":{"level":2,"names":sections}}
        }}],
        "facets":{"genre":{"version":1,"signals":[{"type":"genre/adr@1","paths":[records]}]}}
    });
    let project = json!({
        "projects":[{"name":"local","root":".","revision":"working-tree","gitignore":true}],
        "reference_types":[{"name":"adr","references":label,"definitions":destination}],
        "supersession":{"type":"genre/adr@1","field":"superseded_by","reference_type":"adr"}
    });
    let mut layer = description();
    layer["rules"] = config["rules"].clone();
    layer["overrides"] = config["overrides"].clone();
    Ok(Snapshot {
        config,
        project,
        files: vec!["**/*.md".to_owned(), records],
        layer,
        source: Value::Null,
    })
}

fn bundled(mapping: &Mapping) -> Result<Snapshot, String> {
    if mapping.tag.is_some() {
        return Err("--tag requires a GitHub URL".into());
    }
    if mapping.approve.is_some() {
        return Err("--approve requires a local JSON file or GitHub URL. Omit it for adr@1".into());
    }
    let sections = section_names(mapping);
    decisions(
        mapping.records.as_deref().unwrap_or("docs/decisions"),
        &sections,
    )
}

fn section_names(mapping: &Mapping) -> Vec<String> {
    if mapping.sections.is_empty() {
        vec!["Context".into(), "Decision".into(), "Consequences".into()]
    } else {
        mapping
            .sections
            .iter()
            .map(|name| name.split_whitespace().collect::<Vec<_>>().join(" "))
            .collect()
    }
}

fn prepare_adr_preview(
    args: &mut crate::Arguments,
    cwd: &Path,
    pattern: &str,
) -> Result<crate::PreparedInputs, String> {
    let records = omnicaliber_core::config::compile_pattern(pattern)?.compile_matcher();
    let hint = format!(
        "Expected records matching {pattern}. Use --records DIR to select the decision directory."
    );
    let selected = crate::prepare_check(args, cwd).map_err(|error| format!("{error}\n{hint}"))?;
    if !selected
        .inputs
        .iter()
        .filter_map(|input| input.path())
        .filter_map(|path| path.strip_prefix(cwd).ok())
        .any(|path| records.is_match(path))
    {
        for note in &selected.discovery_notes.notifications {
            if matches!(note.condition, crate::Condition::SkippedSymlink { .. }) {
                eprintln!("{}", note.message);
            }
        }
        return Err(hint);
    }
    Ok(selected)
}

fn check_arguments(snapshot: &Snapshot) -> Result<crate::Arguments, String> {
    if let Some(pattern) = snapshot.files.get(1) {
        for directory in Path::new(pattern).ancestors().skip(1) {
            if directory.is_symlink() {
                return Err(format!(
                    "decision mapping crosses a symbolic link at {}",
                    directory.display()
                ));
            }
        }
    }
    crate::Arguments::try_parse_from(
        [
            "check",
            "--no-env-file",
            "--no-cache",
            "--output-format",
            "json",
            "--",
        ]
        .into_iter()
        .chain(snapshot.files.iter().map(String::as_str)),
    )
    .map_err(|e| e.to_string())
}

pub(crate) async fn run(command: Command) -> Result<u8, String> {
    let (Command::Inspect(mapping) | Command::Try { mapping, .. } | Command::Init(mapping)) =
        &command
    else {
        println!("{}", json!([description()]));
        return Ok(0);
    };
    if mapping.id != ID && matches!(command, Command::Try { summary: true, .. }) {
        return Err("--summary applies only to bundled adr@1".into());
    }
    let snapshot = if mapping.id == ID {
        bundled(mapping)?
    } else {
        github::resolve(mapping, matches!(command, Command::Init(_)))
            .await
            .map_err(|e| format!("{e:#}"))?
    };
    let mut args = check_arguments(&snapshot)?;
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    let config: crate::Config =
        serde_json::from_value(snapshot.config.clone()).map_err(|e| e.to_string())?;
    config
        .clone()
        .compile(&crate::composition::registry()?, &cwd)?;
    args.preview = Some(config);
    if let Command::Try {
        summary,
        full_excerpts,
        text,
        ..
    } = &command
    {
        if *text {
            args.output_format = Some(crate::OutputFormat::Text);
            args.rule_coverage = true;
            eprintln!(
                "Omit --text for the JSON report. Use pack inspect with the same source for rule settings."
            );
        }
        if snapshot.project.is_null() {
            return Box::pin(crate::lint(args)).await;
        }
        // Resolve the temporary inventory against the same checkout as the saved one.
        let mut project = snapshot.project;
        project["projects"][0]["root"] =
            json!(cwd.to_str().ok_or("expected a UTF-8 project root")?);
        let mut file = tempfile::NamedTempFile::new().map_err(|e| e.to_string())?;
        serde_json::to_writer(&mut file, &project).map_err(|e| e.to_string())?;
        args.project = Some(file.path().to_owned());
        if mapping.id == ID {
            let selected = prepare_adr_preview(&mut args, &cwd, &snapshot.files[1])?;
            if *summary {
                args.adr_summary = Some(Box::new(Summary {
                    directory: mapping
                        .records
                        .clone()
                        .unwrap_or_else(|| "docs/decisions".into()),
                    records: omnicaliber_core::config::compile_pattern(&snapshot.files[1])?
                        .compile_matcher(),
                    names: section_names(mapping),
                    full: *full_excerpts,
                }));
            }
            return Box::pin(crate::lint_prepared(args, selected, cwd)).await;
        }
        return Box::pin(crate::lint(args)).await;
    }
    let missing = match crate::prepare_check(&mut args, &cwd) {
        Ok(inputs) if inputs.discovery_notes.failed() => Some(
            inputs
                .discovery_notes
                .notifications
                .into_iter()
                .map(|note| note.message)
                .collect::<Vec<_>>()
                .join("\n"),
        ),
        Ok(_) => None,
        Err(message) => Some(message),
    };
    if matches!(command, Command::Inspect(_)) {
        println!(
            "{}",
            json!({
                "layers":[snapshot.layer],"files":snapshot.files,"config":snapshot.config,
                "project":snapshot.project,"input_error":missing,"source":snapshot.source
            })
        );
        return Ok(if missing.is_some() { 2 } else { 0 });
    }
    if let Some(error) = missing {
        return Err(error);
    }
    snapshot.save(&cwd)?;
    println!(
        "{}",
        json!({"id":snapshot.layer["id"],"config":CONFIG,"project":snapshot.config.get("project"),"source":snapshot.source})
    );
    Ok(0)
}

impl Snapshot {
    fn save(&self, cwd: &Path) -> Result<(), String> {
        if let Some(path) = crate::config_file::find(None, cwd)?.path {
            return Err(format!(
                "{} already exists. Review pack inspect and merge manually.",
                path.display()
            ));
        }
        let lock = cwd.join(crate::sandbox::LOCK);
        match lock.symlink_metadata() {
            Ok(_) => {
                return Err(format!(
                    "{} could change the saved check. Review the existing plugins before merging settings manually.",
                    lock.display()
                ));
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("{}: {error}", lock.display())),
        }
        // Publish the configuration last so discovery never sees a missing inventory.
        for (name, value) in [(PROJECT, &self.project), (CONFIG, &self.config)] {
            if value.is_null() {
                continue;
            }
            let mut file = tempfile::NamedTempFile::new_in(cwd).map_err(|e| e.to_string())?;
            writeln!(file, "{value:#}").map_err(|e| e.to_string())?;
            file.persist_noclobber(cwd.join(name))
                .map_err(|e| format!("cannot create {name}: {e}"))?;
        }
        Ok(())
    }
}

pub(crate) struct Summary {
    records: globset::GlobMatcher,
    directory: String,
    names: Vec<String>,
    full: bool,
}

impl Summary {
    pub(crate) fn print(&self, report: &crate::RunReport) -> bool {
        let mut records = Vec::new();
        let mut problems = Vec::new();
        let mut ok = true;
        let mut truncated = false;
        for artifact in report.artifacts() {
            let path = artifact.path();
            if self.records.is_match(path) {
                let mut row = json!({"path":path, "complete":artifact.is_complete()});
                match artifact
                    .snapshot()
                    .as_ref()
                    .ok_or_else(|| "no checked snapshot".to_owned())
                    .and_then(|snapshot| self.sections(path, snapshot))
                {
                    Ok((sections, clipped)) => {
                        truncated |= clipped;
                        row["sections"] = sections;
                    }
                    Err(error) => {
                        ok = false;
                        row["complete"] = false.into();
                        row["error"] = error.into();
                    }
                }
                records.push(row);
            }
            for finding in artifact.findings() {
                problems
                    .push(json!({"path":path,"rule":finding.rule_id,"message":finding.message}));
            }
            for failure in artifact.failures() {
                problems.push(json!({"path":path,"error":failure.message}));
            }
            for error in artifact.execution_errors() {
                problems.push(json!({"path":path,"error":error.message}));
            }
        }
        if records.is_empty() {
            ok = false;
            problems.push(json!({"error":"no decision record in the check report"}));
        }
        let mut result = json!({"complete":ok && report.exit_code()!=2,
            "records":records,"problems":problems,"command":report.command(),
            "detail":"Remove --summary for the check report"});
        if truncated {
            let mut command = [
                "omnicaliber",
                "pack",
                "try",
                ID,
                "--summary",
                "--full-excerpts",
            ]
            .map(String::from)
            .to_vec();
            command.push(format!("--records={}", self.directory));
            for name in &self.names {
                command.push(format!("--section={name}"));
            }
            result["full_excerpts_argv"] = json!(command);
        }
        println!("{result}");
        ok
    }

    fn sections(
        &self,
        path: &str,
        snapshot: &omnicaliber_core::artifacts::evidence::Snapshot,
    ) -> Result<(Value, bool), String> {
        use omnicaliber_core::artifacts::{
            headings::{HeadingArtifact, HeadingLocation},
            markdown::Document,
            text::{SourceSnapshot, TextSource},
        };
        let bytes =
            omnicaliber_core::plugins::read_stable(Path::new(path), snapshot.byte_length() as u64)?;
        if &omnicaliber_core::artifacts::evidence::Snapshot::new(&bytes) != snapshot {
            return Err("decision changed after checking".into());
        }
        let text = SourceSnapshot::new(String::from_utf8(bytes).map_err(|e| e.to_string())?);
        let document =
            Document::parse_with_front_matter(text.source()).map_err(|e| e.to_string())?;
        let facts = document.heading_facts().map_err(|e| e.to_string())?;
        let mut boundaries = Vec::new();
        for heading in facts
            .headings()
            .iter()
            .filter(|h| h.top_level && h.level.get() <= 2)
        {
            let HeadingLocation::Text(span) = &heading.location else {
                return Err("missing Markdown heading span".into());
            };
            boundaries.push((heading, span));
        }
        let mut sections = Vec::new();
        let mut truncated = false;
        for name in &self.names {
            let mut found = false;
            for (index, (heading, span)) in boundaries.iter().enumerate() {
                if heading.level.get() != 2 || heading.text != *name {
                    continue;
                }
                found = true;
                let position = text.position(span.start).ok_or("invalid heading start")?;
                let end = boundaries
                    .get(index + 1)
                    .map_or(text.source().len(), |(_, next)| next.start);
                let body = text
                    .source()
                    .get(span.end..end)
                    .ok_or("invalid section extent")?
                    .trim();
                let limit = if self.full {
                    None
                } else {
                    body.char_indices().nth(100).map(|(i, _)| i)
                };
                let mut item = json!({"name":name,"line":position.line,"column":position.column,
                    "excerpt":&body[..limit.unwrap_or(body.len())]});
                if limit.is_some() {
                    truncated = true;
                    item["truncated"] = true.into();
                }
                sections.push(item);
            }
            if !found {
                sections.push(json!({"name":name,"missing":true}));
            }
        }
        Ok((Value::Array(sections), truncated))
    }
}
