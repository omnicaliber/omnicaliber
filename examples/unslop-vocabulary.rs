//! Deterministic vocabulary rule with project and per-document exceptions.
use std::{collections::HashSet, error::Error, path::PathBuf, process::ExitCode};

use clap::Parser;
use omnicaliber_core::{
    artifacts::markdown::{Document, FrontMatterValue},
    rules::Finding,
};
use regex::Regex;

// Snapshot of AI_VOCAB in the personal unslop skill's scripts/unslop_scan.py.
const VOCABULARY: &str = include_str!("unslop-vocabulary.txt");

type Result<T> = std::result::Result<T, Box<dyn Error>>;

#[derive(Parser)]
struct Args {
    file: PathBuf,
    /// Project exceptions: one term per line; blank lines and # comments ignored.
    #[arg(long)]
    allowlist: Option<PathBuf>,
}

fn normalize(term: &str) -> String {
    term.trim().to_lowercase()
}

fn check(document: &Document<'_>, project_allow: &HashSet<String>) -> Result<Vec<Finding>> {
    let mut allowed = project_allow.clone();
    if let Some(node) = document
        .front_matter()
        .and_then(|matter| matter.get("unslop_allow"))
    {
        let FrontMatterValue::Sequence(items) = &node.value else {
            return Err("unslop_allow must be a list of strings".into());
        };
        for item in items {
            let term = item
                .as_str()
                .ok_or("unslop_allow must contain only strings")?;
            if term.trim().is_empty() {
                return Err("unslop_allow terms must not be empty".into());
            }
            allowed.insert(normalize(term));
        }
    }
    let alternatives = VOCABULARY
        .lines()
        .map(regex::escape)
        .collect::<Vec<_>>()
        .join("|");
    let pattern = Regex::new(&format!(r"(?i)\b(?:{alternatives})\b"))?;
    let prose = document.prose();
    let mut findings = Vec::new();
    for matched in pattern.find_iter(prose.text()) {
        if allowed.contains(&normalize(matched.as_str())) {
            continue;
        }
        let occurrence = prose.occurrence(matched.range())?;
        // The primary span is the first fragment if emphasis splits a word.
        if let Some(span) = occurrence.spans.first() {
            findings.push(Finding {
                rule_id: omnicaliber_core::rule_id::RuleId::from_static(
                    "example/unslop-vocabulary",
                ),
                finding_code: None,
                reference_type: None,
                structured: None,
                message: format!(
                    "Consider a plainer word than {:?}, or allow this domain term.",
                    matched.as_str()
                ),
                span: span.clone(),
                related: Vec::new(),
                frequency: None,
                confidence: None,
                fix: None,
            });
        }
    }
    Ok(findings)
}

fn run(args: Args) -> Result<ExitCode> {
    let project_allow = args.allowlist.map_or_else(
        || Ok(HashSet::new()),
        |path| -> Result<_> {
            Ok(std::fs::read_to_string(path)?
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty() && !line.starts_with('#'))
                .map(normalize)
                .collect())
        },
    )?;
    let source = std::fs::read_to_string(&args.file)?;
    let document = Document::parse_with_front_matter(&source)?;
    let findings = check(&document, &project_allow)?;
    for finding in &findings {
        let position = document
            .position(finding.span.start)
            .ok_or("invalid finding position")?;
        println!(
            "{}:{}:{}: {}: {}",
            args.file.display(),
            position.line,
            position.column,
            finding.rule_id,
            finding.message
        );
    }
    Ok(if findings.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

fn main() -> ExitCode {
    match run(Args::parse()) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn combines_allowlists_without_leaking_between_documents() -> Result<()> {
        let project = HashSet::from([normalize(" LANDSCAPE ")]);
        let source = "---\nunslop_allow: [VECTOR, ' Leverage ']\n---\nLandscape leverage DELVE.\n";
        let document = Document::parse_with_front_matter(source)?;
        let findings = check(&document, &project)?;
        assert_eq!(findings.len(), 1);
        assert_eq!(
            document.source_text(findings[0].span.clone()),
            Some("DELVE")
        );
        let other = Document::parse_with_front_matter("leverage landscapes undelved")?;
        assert_eq!(check(&other, &project)?.len(), 1);
        Ok(())
    }

    #[test]
    fn maps_decoded_prose_and_excludes_metadata_and_code() -> Result<()> {
        let source = "---\ntitle: delve\n---\n🦀 de**lv**e &#100;elve `delve`\n\n```\ndelve\n```\n";
        let document = Document::parse_with_front_matter(source)?;
        let findings = check(&document, &HashSet::new())?;
        assert_eq!(findings.len(), 2);
        assert_eq!(document.source_text(findings[0].span.clone()), Some("de"));
        assert_eq!(
            document.source_text(findings[1].span.clone()),
            Some("&#100;elve")
        );
        Ok(())
    }

    #[test]
    fn rejects_invalid_file_allowlists() -> Result<()> {
        for value in ["delve", "null", "[123]", "['']", "{}"] {
            let source = format!("---\nunslop_allow: {value}\n---\ndelve");
            let document = Document::parse_with_front_matter(&source)?;
            assert!(check(&document, &HashSet::new()).is_err(), "{value}");
        }
        Ok(())
    }
}
