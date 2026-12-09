//! Approved-corpus boundaries and cross-language search contract.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
use omnicaliber_core::retrieval::{Corpus, Source};

fn source(path: &str, text: &str) -> Source {
    Source {
        path: path.into(),
        text: text.into(),
        markdown: true,
        authority: "approved".into(),
        scope: "current".into(),
    }
}

#[test]
fn exclusions_preserve_unicode_and_qualifications() {
    let text = "# Current\nCafé permits exports.\nExcept private tenants.\n\n## Draft: next release\nUnlimited exports.\n### Detail\nDraft child.\n## Current limits\nTen exports.\n## Someday\nNo quotas.\n";
    let corpus = Corpus::new(vec![source("spec.md", text)]).unwrap();
    let doc = &corpus.documents()[0];
    assert_eq!(doc.excluded.len(), 2);
    for passage in &doc.passages {
        assert_eq!(&text[passage.span.clone()], passage.text);
    }
    assert!(doc.passages[0].text.contains("Except private tenants"));
    assert_eq!(
        corpus
            .search("unlimited quotas child", 10)
            .unwrap()
            .total_matches,
        0
    );
    assert_eq!(corpus.search("CAFÉ", 10).unwrap().documents, [0]);
    assert_eq!(corpus.search("Ten", 10).unwrap().documents, [0]);
}

#[test]
fn every_semantic_dependency_changes_corpus_identity() {
    let original = source("spec.md", "Exports require approval.");
    let corpus = Corpus::new(vec![original.clone()]).unwrap();
    for changed in [
        source("spec.md", "Exports need no approval."),
        source("renamed.md", &original.text),
        Source {
            authority: "revoked".into(),
            ..original.clone()
        },
        Source {
            scope: "next release".into(),
            ..original.clone()
        },
        Source {
            markdown: false,
            text: "## Draft\nExports require approval.".into(),
            ..original.clone()
        },
    ] {
        assert_ne!(
            corpus.digest(),
            Corpus::new(vec![changed]).unwrap().digest()
        );
    }
    let added = Corpus::new(vec![
        original.clone(),
        source("new.md", "Exports are forbidden."),
    ])
    .unwrap();
    assert_ne!(corpus.digest(), added.digest());
    assert_eq!(
        Corpus::new(vec![original]).unwrap().digest(),
        corpus.digest()
    );
}

#[test]
fn bounded_search_reports_omitted_hits_and_rejects_invalid_inventory() {
    let corpus = Corpus::new(vec![
        source("a", "exports"),
        source("b", "exports"),
        source("c", "distractor"),
    ])
    .unwrap();
    let found = corpus.search("exports", 1).unwrap();
    assert_eq!(found.documents, [0]);
    assert_eq!(found.total_matches, 2);
    assert!(corpus.search("", 10).is_err());
    assert!(corpus.search("exports", 0).is_err());
    assert!(Corpus::new(vec![]).is_err());
    assert!(Corpus::new(vec![source("a", "one"), source("a", "two")]).is_err());
    assert!(
        Corpus::new(vec![Source {
            authority: String::new(),
            ..source("a", "one")
        }])
        .is_err()
    );
}

#[test]
fn fenced_and_setext_headings_follow_commonmark() {
    let corpus = Corpus::new(vec![source(
        "a",
        "```md\n## Draft\n```\nCurrent.\n\nDraft\n-----\nFuture.\n\nCurrent\n-------\nPresent.",
    )])
    .unwrap();
    assert_eq!(corpus.search("Future", 10).unwrap().total_matches, 0);
    assert_eq!(corpus.search("Present", 10).unwrap().documents, [0]);
}

#[test]
fn selected_sections_include_descendant_exceptions_and_parent_qualifications() {
    let corpus = Corpus::new(vec![source("a", "# Policy\nApplies only to current plans.\n## Exports\nExports are enabled.\n### Exceptions\nPrivate tenants cannot export.\n## Billing\nFees apply.")]).unwrap();
    let selected = corpus.select(&[1]).unwrap();
    assert_eq!(
        selected[0]
            .passages
            .iter()
            .map(|p| p.id)
            .collect::<Vec<_>>(),
        [0, 1, 2]
    );
    assert_eq!(selected[0].omitted.len(), 1);
    assert!(
        selected[0].passages[2]
            .text
            .contains("Private tenants cannot export")
    );
    assert_eq!(corpus.select(&[2]).unwrap()[0].passages.len(), 3);
    assert!(corpus.select(&[100]).is_err());
    assert!(corpus.select(&[1, 1]).is_err());
}
