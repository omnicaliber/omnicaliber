//! PDF, Markdown, HTML, SVG, or email -> semantic overlay -> rule -> baseline.
mod revisions_support;

use std::path::Path;

use omnicaliber_core::{
    artifacts::{email, evidence::Snapshot, html, markdown, svg},
    execution::revision_capture::CapturedRevision,
    formats::Format,
    pdf_text::Poppler,
};

fn extract(
    path: &Path,
    pdf_command: &str,
) -> Result<(CapturedRevision, serde_json::Value), String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let original = Snapshot::new(&bytes);
    let format = Format::from_path(path).ok_or("unrecognized file extension")?;
    let (captured, mut pipeline) = if format == Format::Pdf {
        let version = std::process::Command::new(pdf_command)
            .arg("-v")
            .output()
            .map_err(|e| e.to_string())?;
        if !version.status.success() {
            return Err("cannot establish Poppler version".into());
        }
        let version = format!(
            "{}{}",
            String::from_utf8_lossy(&version.stdout),
            String::from_utf8_lossy(&version.stderr)
        );
        let version = version
            .lines()
            .next()
            .filter(|s| !s.is_empty())
            .ok_or("empty Poppler version")?;
        let extracted = Poppler::new(pdf_command).extract(&bytes)?;
        revisions_support::evaluate(
            &extracted.document,
            &original,
            format!("{version}:-bbox-layout:-enc=UTF-8:native-text-v1"),
            extracted.errors,
        )?
    } else {
        let source = std::str::from_utf8(&bytes).map_err(|e| e.to_string())?;
        let contract = format!("{}:native-prose-v1", format.name());
        match format {
            Format::Markdown => revisions_support::evaluate(
                &markdown::Document::parse(source),
                &original,
                contract,
                vec![],
            )?,
            Format::Html => revisions_support::evaluate(
                &html::Document::parse(source).map_err(|e| e.to_string())?,
                &original,
                contract,
                vec![],
            )?,
            Format::Svg => revisions_support::evaluate(
                &svg::Document::parse(source)?,
                &original,
                contract,
                vec![],
            )?,
            Format::Email => revisions_support::evaluate(
                &email::Document::parse(source)?,
                &original,
                contract,
                vec![],
            )?,
            _ => return Err("supported formats: pdf, md, html, svg, eml".into()),
        }
    };
    pipeline["path"] = serde_json::json!(path);
    pipeline["format"] = serde_json::json!(format.name());
    Ok((captured, pipeline))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [before, after, rest @ ..] = args.as_slice() else {
        return Err("usage: extraction-revisions BEFORE AFTER [PDFTOTEXT_EXECUTABLE]".into());
    };
    if rest.len() > 1 {
        return Err("too many arguments".into());
    }
    let command = rest.first().map_or("pdftotext", String::as_str);
    revisions_support::report(
        &extract(Path::new(before), command)?,
        &extract(Path::new(after), command)?,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use omnicaliber_core::{
        artifacts::evidence::Location,
        finding_management::{baseline::Baseline, revisions::State},
    };

    fn verify(format: &str) -> Result<(), String> {
        let root = Path::new("examples/extraction-revisions");
        let (old, _) = extract(&root.join(format!("before.{format}")), "pdftotext")?;
        let mut baseline = Baseline::empty();
        baseline.insert_revision(
            "before",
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
            let (current, _) = extract(&root.join(format!("{name}.{format}")), "pdftotext")?;
            let result = baseline.apply_revision(&current.revision)?;
            assert_eq!(result.matches.len(), count);
            assert!(
                result
                    .matches
                    .iter()
                    .all(|m| m.state == state && m.accepted == (state == State::Exact))
            );
            assert_eq!(current.findings.len(), count);
            assert!(current.findings.iter().all(|d| d.fragments.len() >= 2));
        }
        if format == "pdf" {
            let (current, _) = extract(&root.join("page-inserted.pdf"), "pdftotext")?;
            assert!(baseline.apply_revision(&current.revision)?.matches[0].accepted);
            assert!(
                current.findings[0].fragments[0]
                    .evidence
                    .locations()
                    .iter()
                    .all(|l| matches!(l, Location::PdfText { page: 2, .. }))
            );
            let (partial, _) = extract(&root.join("partial.pdf"), "pdftotext")?;
            assert_eq!(partial.findings.len(), 1);
            assert!(!partial.revision.failures.is_empty());
            assert_eq!(
                baseline.apply_revision(&partial.revision)?.matches[0].state,
                State::Unassessed
            );
        }
        Ok(())
    }

    #[test]
    fn native_prose_adapters_share_revision_capability() -> Result<(), String> {
        for format in ["md", "html", "svg", "eml"] {
            verify(format)?;
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires installed Poppler pdftotext"]
    fn real_pdf_page_locations_and_partial_extraction() -> Result<(), String> {
        verify("pdf")
    }
}
