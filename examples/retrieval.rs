//! Approved-corpus retrieval: capture caller-approved documents, search them with
//! literal terms, and select whole sections as evidence with their original byte
//! ranges. A rule host uses this to bound what a reviewer (human or model) may
//! cite. The Python and JavaScript bindings expose the same operations as
//! `search_json` and `select_json`.
//!
//! The corpus is synthetic. `Draft` and `Someday` sections are not approved
//! content, so they are excluded from every passage, and the evidence records
//! their ranges instead of dropping them silently.
//!
//! Run with `cargo run --example retrieval`.
use omnicaliber_core::retrieval::{Corpus, Evidence, Source};

const HANDBOOK: &str = "\
# Operations handbook

## Backups

Nightly backups run at 02:00 UTC and are retained for 30 days.

### Restores

A restore request needs approval from the on-call lead.

## Monitoring

Alerts page the on-call lead after five minutes of errors.

## Draft: longer retention

Backups may be retained for 90 days.
";

const POLICY: &str = "\
# Data policy

Customer data is stored in the EU region. Backup copies stay in the same region.
";

fn source(path: &str, text: &str, authority: &str) -> Source {
    Source {
        path: path.to_owned(),
        text: text.to_owned(),
        markdown: true,
        authority: authority.to_owned(),
        scope: "current operations".to_owned(),
    }
}

fn main() -> Result<(), String> {
    let corpus = Corpus::new(vec![
        source("handbook.md", HANDBOOK, "operations runbook"),
        source("policy.md", POLICY, "approved policy"),
    ])?;
    println!("corpus digest {}", corpus.digest());
    for document in corpus.documents() {
        println!(
            "document {} {} ({}): {} passages, excluded {:?}",
            document.id,
            document.path,
            document.authority,
            document.passages.len(),
            document.excluded
        );
    }

    // Terms are case-insensitive literals with OR semantics; documents rank by
    // how many distinct terms they contain. The 90-day claim sits in a Draft
    // section, so "90" matches nothing. A miss is not evidence of absence.
    for query in ["backup retained", "90"] {
        let search = corpus.search(query, 5)?;
        println!(
            "search {:?}: documents {:?} of {} matches",
            search.query, search.documents, search.total_matches
        );
    }

    // Select the "Restores" body section. Its parent heading introductions come
    // along automatically, and the unselected eligible ranges are recorded as
    // omitted rather than discarded.
    let restores = corpus
        .documents()
        .iter()
        .flat_map(|document| &document.passages)
        .find(|passage| passage.selectable && passage.text.contains("restore request"))
        .ok_or("the handbook has no restore section")?;
    for evidence in corpus.select(&[restores.id])? {
        print_evidence(&evidence);
    }
    Ok(())
}

fn print_evidence(evidence: &Evidence) {
    println!("evidence from {}:", evidence.path);
    for passage in &evidence.passages {
        println!(
            "  passage {} at bytes {}..{}: {:?}",
            passage.id,
            passage.span.start,
            passage.span.end,
            passage.text.trim()
        );
    }
    println!("  omitted eligible ranges {:?}", evidence.omitted);
}
