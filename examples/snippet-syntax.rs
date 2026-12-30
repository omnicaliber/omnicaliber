//! Return parser diagnostics for each supplied example in input order.
use omnicaliber_syntax::{Language, extract_declarations};
use serde::Deserialize;
use std::io;

#[derive(Deserialize)]
struct Snippet {
    language: String,
    source: String,
}

fn diagnose(snippets: Vec<Snippet>) -> Vec<Option<Vec<String>>> {
    snippets
        .into_iter()
        .map(|snippet| {
            let language = Language::from_name(&snippet.language)?;
            Some(extract_declarations(&snippet.source, language).errors)
        })
        .collect()
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let snippets: Vec<Snippet> = serde_json::from_reader(io::stdin().lock())?;
    serde_json::to_writer(io::stdout().lock(), &diagnose(snippets))?;
    Ok(())
}

#[test]
fn unsupported_language_keeps_other_diagnostics() {
    let results = diagnose(vec![
        Snippet {
            language: "python".into(),
            source: "def broken(".into(),
        },
        Snippet {
            language: "bash".into(),
            source: "echo hello".into(),
        },
    ]);
    assert!(matches!(results.as_slice(), [Some(errors), None] if !errors.is_empty()));
}
