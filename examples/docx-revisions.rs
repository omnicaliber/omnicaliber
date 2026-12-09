//! DOCX -> semantic requirement overlay -> rule -> grounded revision comparison.
mod revisions_support;

use omnicaliber_core::{docx::Xberg, execution::revision_capture::CapturedRevision};
use std::path::Path;

async fn extract(
    backend: &Xberg,
    path: &Path,
) -> Result<(CapturedRevision, serde_json::Value), String> {
    let extracted = backend
        .extract(&std::fs::read(path).map_err(|e| e.to_string())?)
        .await?;
    let mapped = extracted.mapped_text()?;
    let mut failures = mapped.omissions().to_vec();
    if extracted.has_warnings() {
        failures.push("extraction warnings require review".into());
    }
    let (captured, mut pipeline) = revisions_support::evaluate(
        &mapped,
        &extracted.original,
        format!(
            "{}:{}:node-text-v1",
            extracted.provider, extracted.configuration
        ),
        failures,
    )?;
    pipeline["path"] = serde_json::json!(path);
    pipeline["extraction"] = serde_json::to_value(extracted).map_err(|e| e.to_string())?;
    pipeline["mapped"] = serde_json::to_value(mapped).map_err(|e| e.to_string())?;
    Ok((captured, pipeline))
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [before, after, rest @ ..] = args.as_slice() else {
        return Err("usage: docx-revisions BEFORE.docx AFTER.docx [XBERG_EXECUTABLE]".into());
    };
    if rest.len() > 1 {
        return Err("too many arguments".into());
    }
    let backend = rest.first().map_or_else(Xberg::default, Xberg::new);
    revisions_support::report(
        &extract(&backend, Path::new(before)).await?,
        &extract(&backend, Path::new(after)).await?,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use omnicaliber_core::{
        artifacts::evidence::Location,
        finding_management::{baseline::Baseline, revisions::State},
    };

    #[tokio::test]
    #[ignore = "requires pinned Xberg; set XBERG_EXECUTABLE"]
    async fn real_docx_overlay_rule_and_baseline() -> Result<(), String> {
        let backend = Xberg::new(std::env::var_os("XBERG_EXECUTABLE").unwrap_or("xberg".into()));
        let root = Path::new("examples/docx-revisions");
        let (old, _) = extract(&backend, &root.join("before.docx")).await?;
        let mut baseline = Baseline::empty();
        baseline.insert_revision(
            "before.docx",
            old.revision.clone(),
            old.revision
                .occurrences
                .iter()
                .map(|o| o.id.clone())
                .collect(),
        )?;
        for (name, state, count) in [
            ("inserted", State::Exact, 1),
            ("duplicate", State::Ambiguous, 2),
            ("support-edited", State::Unmatched, 1),
        ] {
            let (current, _) = extract(&backend, &root.join(format!("{name}.docx"))).await?;
            let result = baseline.apply_revision(&current.revision)?;
            assert_eq!(result.matches.len(), count);
            assert!(
                result
                    .matches
                    .iter()
                    .all(|m| m.state == state && m.accepted == (state == State::Exact))
            );
            if name == "inserted" {
                assert!(
                    matches!(&current.findings[0].fragments[0].evidence.locations()[0], Location::DerivedNode { node, .. } if node.ordinal == 3)
                );
            }
        }
        Ok(())
    }
}
