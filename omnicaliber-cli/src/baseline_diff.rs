//! Render stored acceptance changes without running analysis or writing baselines.
use std::{io::Write, path::PathBuf};

use omnicaliber_core::finding_management::baseline::diff::{Diff, Observation};

#[derive(clap::Args)]
pub(crate) struct Options {
    /// Previous baseline file.
    old: PathBuf,
    /// Proposed baseline file.
    new: PathBuf,
    /// Report format.
    #[arg(long, value_parser = ["text", "json"], default_value = "text")]
    output_format: String,
}

pub(crate) fn run(options: &Options) -> Result<u8, String> {
    let result = crate::baseline::read(&options.old)
        .and_then(|old| old.diff(&crate::baseline::read(&options.new)?));
    let (output, status) = match (result, options.output_format.as_str()) {
        (Ok(diff), "json") => (
            serde_json::to_string_pretty(&diff).map_err(|e| e.to_string())?,
            0,
        ),
        (Ok(diff), _) => (render(&diff), 0),
        (Err(error), "json") => (
            serde_json::json!({"version": 2, "error": error}).to_string(),
            2,
        ),
        (Err(error), _) => return Err(error),
    };
    writeln!(std::io::stdout().lock(), "{output}").map_err(|e| e.to_string())?;
    Ok(status)
}

fn render(diff: &Diff) -> String {
    use std::fmt::Write as _;
    let mut output = format!(
        "Accepted findings: {} added, {} removed from baseline, {} unchanged\n",
        diff.counts.added, diff.counts.removed, diff.counts.unchanged,
    );
    output.push_str("Removals do not establish that defects were fixed.\n");
    if diff.uncertain {
        output
            .push_str("Correspondence is uncertain; inspect ambiguous/unassessed entries below.\n");
    }
    if !diff.rules.is_empty() {
        output.push_str("By rule (observations count additions and removals and may overlap):\n");
    }
    for rule in &diff.rules {
        let _ = write!(
            output,
            "  {}: affected files {}, +{} -{} ({} unchanged)",
            rule.rule,
            rule.affected_files,
            rule.counts.added,
            rule.counts.removed,
            rule.counts.unchanged
        );
        if let Some(first) = rule.groups.first() {
            let _ = write!(output, ", starting at group {first}");
        }
        output.push('\n');
        for (fact, count) in &rule.observations {
            let _ = writeln!(output, "    {}: {count}", label(*fact));
        }
    }
    for scope in &diff.scope_changes {
        let _ = writeln!(
            output,
            "Evaluation scopes changed: {:?} -> {:?}",
            scope.old_file, scope.new_file
        );
        let _ = writeln!(output, "  old: {:?}\n  new: {:?}", scope.old, scope.new);
    }
    for (index, group) in diff.groups.iter().enumerate() {
        if group.counts.added == 0 && group.counts.removed == 0 {
            continue;
        }
        let _ = writeln!(
            output,
            "\nGroup {index}: {} / {:?}: +{} -{} ({} unchanged)",
            group.rule,
            group.file,
            group.counts.added,
            group.counts.removed,
            group.counts.unchanged
        );
        for (sign, changes) in [("+", &group.added), ("-", &group.removed)] {
            for change in changes {
                let item = &change.occurrence;
                let _ = writeln!(output, "  {sign} {:?}: {:?}", item.id, item.message);
                let _ = writeln!(
                    output,
                    "    {:?}: {} (candidates: {:?})",
                    change.correspondence.state,
                    change.correspondence.reason,
                    change.correspondence.candidates
                );
                for fact in &change.observations {
                    let _ = writeln!(output, "    {}", label(*fact));
                }
                for anchor in &item.anchors {
                    let _ = writeln!(
                        output,
                        "    {:?}/{:?}: {:?}",
                        anchor.role, anchor.story, anchor.text
                    );
                }
                for location in &item.locations {
                    let _ = writeln!(output, "    excerpt: {:?}", location.excerpt);
                }
            }
        }
    }
    output
}

fn label(fact: Observation) -> &'static str {
    match fact {
        Observation::AcceptanceEdit => "acceptance edited",
        Observation::CauseUnknown => "cause unknown",
        Observation::SourceChanged => "source snapshot changed",
        Observation::RepresentationChanged => "analysis representation changed",
        Observation::CheckMissing => "check missing on opposite side",
        Observation::IdentityChanged => "stored rule identity changed",
        Observation::ExtractionChanged => "extraction changed",
        Observation::ScopeChanged => "scope changed",
    }
}
