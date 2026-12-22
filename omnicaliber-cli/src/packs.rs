//! Materialize a policy pack as ordinary CLI configuration and project inputs.
mod github;
use clap::Parser;
use serde_json::{Value, json};
use std::{io::Write, path::Path};

const ID: &str = "adr@1";
const CONFIG: &str = "omnicaliber.json";
const PROJECT: &str = "omnicaliber-project.json";

#[derive(clap::Subcommand)]
pub(crate) enum Command {
    /// List bundled policies as JSON.
    List,
    /// Print the effective configuration and check input availability.
    Inspect(Mapping),
    /// Run the selected rules without reading project configuration.
    Try(Mapping),
    /// Create project files without overwriting existing policy.
    Init(Mapping),
}

#[derive(clap::Args)]
pub(crate) struct Mapping {
    /// Bundled pack ID, JSON file path or GitHub repository URL.
    id: String,
    /// Select an exact GitHub release instead of the latest stable release.
    #[arg(long)]
    tag: Option<String>,
    /// Require the inspected SHA-256 for files or GitHub packs. Mandatory for init.
    #[arg(long)]
    approve: Option<String>,
    /// Directory of numbered decisions. Defaults to docs/decisions for adr@1.
    #[arg(long)]
    records: Option<String>,
    /// Required level-two heading. Repeat to replace the bundled set.
    #[arg(long = "section")]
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

pub(crate) async fn run(command: Command) -> Result<u8, String> {
    let (Command::Inspect(mapping) | Command::Try(mapping) | Command::Init(mapping)) = &command
    else {
        println!("{}", json!([description()]));
        return Ok(0);
    };
    let snapshot = if mapping.id == ID {
        if mapping.tag.is_some() || mapping.approve.is_some() {
            return Err("--tag and --approve require a GitHub URL".into());
        }
        let sections = if mapping.sections.is_empty() {
            vec!["Context".into(), "Decision".into(), "Consequences".into()]
        } else {
            mapping.sections.clone()
        };
        decisions(
            mapping.records.as_deref().unwrap_or("docs/decisions"),
            &sections,
        )?
    } else {
        github::resolve(mapping, matches!(command, Command::Init(_)))
            .await
            .map_err(|e| format!("{e:#}"))?
    };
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
    let mut args = crate::Arguments::try_parse_from(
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
    .map_err(|e| e.to_string())?;
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    let config: crate::Config =
        serde_json::from_value(snapshot.config.clone()).map_err(|e| e.to_string())?;
    config
        .clone()
        .compile(&crate::composition::registry()?, &cwd)?;
    args.preview = Some(config);
    if matches!(command, Command::Try(_)) {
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
