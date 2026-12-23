//! Render stored acceptance changes without running analysis or writing baselines.
use omnicaliber_core::artifacts::revisions::Evaluation;
use std::{collections::BTreeMap, fmt::Write as _, io::Write, path::PathBuf};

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
    render_scopes(diff, &mut output);
    output
}

#[derive(Default, Eq, PartialEq, Ord, PartialOrd)]
struct Scopes<'a> {
    old: Vec<&'a Evaluation>,
    new: Vec<&'a Evaluation>,
}

#[derive(Eq, PartialEq, Ord, PartialOrd)]
enum Difference<'a> {
    OldOnly,
    NewOnly,
    Both(Scopes<'a>),
}

fn render_scopes(diff: &Diff, output: &mut String) {
    let mut counts = BTreeMap::new();
    for file in &diff.scope_changes {
        let mut checks = BTreeMap::<_, Scopes>::new();
        for scope in &file.old {
            checks.entry(&scope.check).or_default().old.push(scope);
        }
        for scope in &file.new {
            checks.entry(&scope.check).or_default().new.push(scope);
        }
        for (check, scopes) in checks {
            let difference = match (&scopes.old[..], &scopes.new[..]) {
                ([], _) => Difference::NewOnly,
                (_, []) => Difference::OldOnly,
                (old, new) if old == new => continue,
                _ => Difference::Both(scopes),
            };
            *counts.entry((check, difference)).or_insert(0_usize) += 1;
        }
    }
    if !counts.is_empty() {
        output.push_str(
            "Stored evaluation differences (see scope_changes with --output-format json):\n",
        );
    }
    for ((check, difference), files) in counts {
        let rule = omnicaliber_core::rule_id::check_rule(check);
        let _ = write!(output, "  {rule:?}");
        if rule != check
            && let Some((_, subcheck)) = check.split_once('+')
        {
            let _ = write!(output, " / {subcheck:?}");
        }
        let _ = write!(output, " (files: {files}): ");
        match difference {
            Difference::NewOnly => output.push_str("recorded only in new baseline"),
            Difference::OldOnly => output.push_str("recorded only in old baseline"),
            Difference::Both(scopes) => render_difference(&scopes, output),
        }
        output.push('\n');
    }
}

fn render_difference(scopes: &Scopes<'_>, output: &mut String) {
    match (scopes.old.as_slice(), scopes.new.as_slice()) {
        ([old], [new]) => {
            let old = serde_json::json!(old);
            let new = serde_json::json!(new);
            let mut separator = "";
            for field in [
                "semantics",
                "extraction",
                "scope",
                "complete",
                "absence_complete",
            ] {
                if old[field] != new[field] {
                    if old[field] == "" || new[field] == "" {
                        let _ = write!(output, "{separator}{field} unknown on one side");
                    } else {
                        let _ = write!(
                            output,
                            "{separator}{field} {} -> {}",
                            old[field], new[field]
                        );
                    }
                    separator = ", ";
                }
            }
        }
        // Multiple scopes for one check have no stable pairing.
        (old, new) => {
            let _ = write!(
                output,
                "only in old {}, only in new {}",
                unique_scopes(old, new),
                unique_scopes(new, old)
            );
        }
    }
}

fn unique_scopes(scopes: &[&Evaluation], other: &[&Evaluation]) -> serde_json::Value {
    let mut values = Vec::new();
    for scope in scopes {
        if other.binary_search(scope).is_err() {
            let mut fields = serde_json::json!(scope);
            if let Some(object) = fields.as_object_mut() {
                object.remove("check");
            }
            values.push(fields);
        }
    }
    serde_json::Value::Array(values)
}

fn label(fact: Observation) -> &'static str {
    match fact {
        Observation::AcceptanceEdit => "acceptance edited",
        Observation::CauseUnknown => "cause unknown",
        Observation::SourceChanged => "source snapshot changed",
        Observation::RepresentationChanged => "analysis representation changed",
        Observation::CheckMissing => "check not recorded on opposite side",
        Observation::IdentityChanged => "stored rule identity changed",
        Observation::ExtractionChanged => "extraction changed",
        Observation::ScopeChanged => "scope changed",
    }
}
