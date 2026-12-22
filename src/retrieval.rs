//! Immutable approved corpora and bounded lexical discovery shared by rule hosts.
use std::ops::Range;

use base64::Engine as _;
use pulldown_cmark::{Event, Parser, Tag, TagEnd};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Caller-designated source. Authority and applicability are explicit policy.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    /// Navigable caller-owned source identity, usually a path.
    pub path: String,
    /// Immutable original UTF-8 content.
    pub text: String,
    /// Whether to parse CommonMark headings; false treats all bytes as plain text.
    pub markdown: bool,
    /// Authority granted by the caller, never inferred from similarity.
    pub authority: String,
    /// Product, version, period, or other applicability restriction.
    pub scope: String,
}

/// Original source bytes retained after policy exclusions.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Passage {
    /// Corpus-local section identity.
    pub id: usize,
    /// Parent section introductions retained when this section is selected.
    pub ancestors: Vec<usize>,
    /// Whether this section contains body content, rather than only a heading.
    pub selectable: bool,
    /// Original UTF-8 byte range.
    pub span: Range<usize>,
    /// Exact original bytes in the range.
    pub text: String,
}

/// One document with explicit eligibility exclusions and snapshot identity.
#[derive(Clone, Debug, Serialize)]
pub struct Evidence {
    /// Stable within this corpus generation.
    pub id: usize,
    /// Original path.
    pub path: String,
    /// SHA-256 of the complete original, including excluded material.
    pub digest: String,
    /// Complete original byte count, including exclusions.
    pub byte_length: usize,
    /// Caller-designated authority.
    pub authority: String,
    /// Caller-designated applicability.
    pub scope: String,
    /// All eligible source ranges, in original order.
    pub passages: Vec<Passage>,
    /// Excluded Draft/Someday sections, including their descendants.
    pub excluded: Vec<Range<usize>>,
    /// Eligible ranges omitted from this evidence selection; empty in a full read.
    pub omitted: Vec<Range<usize>>,
}

/// Immutable, complete inventory of the explicitly supplied approved sources.
#[derive(Clone, Debug, Serialize)]
pub struct Corpus {
    digest: String,
    documents: Vec<Evidence>,
}

/// Bounded search result. A miss never establishes semantic absence.
#[derive(Clone, Debug, Serialize)]
pub struct Search {
    /// Query actually executed by Rust.
    pub query: String,
    /// Matching document IDs in descending lexical score, then source order.
    pub documents: Vec<usize>,
    /// Total matching documents before the result limit.
    pub total_matches: usize,
}

impl Corpus {
    /// Capture an explicit corpus. Empty, duplicate, or oversized inputs fail.
    /// # Errors
    /// Rejects invalid authority, scope, source identities, or size limits.
    pub fn new(sources: Vec<Source>) -> Result<Self, String> {
        if sources.is_empty() || sources.len() > 256 {
            return Err("approved corpus requires 1..256 documents".into());
        }
        let mut paths = std::collections::BTreeSet::new();
        let mut total = 0;
        let mut documents = Vec::new();
        let mut next_passage = 0;
        for source in sources {
            total += source.text.len();
            if source.path.trim().is_empty()
                || source.authority.trim().is_empty()
                || source.scope.trim().is_empty()
                || source.text.trim().is_empty()
                || !paths.insert(source.path.clone())
                || total > 8 * 1024 * 1024
            {
                return Err("invalid, duplicate, empty, or oversized approved source".into());
            }
            let excluded = if source.markdown {
                excluded_sections(&source.text)
            } else {
                Vec::new()
            };
            let passages = sections(&source, &excluded, &mut next_passage);
            documents.push(Evidence {
                id: documents.len(),
                path: source.path,
                digest: hash(source.text.as_bytes()),
                byte_length: source.text.len(),
                authority: source.authority,
                scope: source.scope,
                passages,
                excluded,
                omitted: Vec::new(),
            });
        }
        if documents
            .iter()
            .all(|doc| doc.passages.iter().all(|p| p.text.trim().is_empty()))
        {
            return Err("approved corpus contains no eligible content".into());
        }
        let digest = hash(
            &serde_json::to_vec(&("approved-corpus-v1", &documents)).map_err(|e| e.to_string())?,
        );
        Ok(Self { digest, documents })
    }

    /// Digest of membership, bytes, authority, scope, and extraction version.
    #[must_use]
    pub fn digest(&self) -> &str {
        &self.digest
    }

    /// Complete eligible documents with original locations.
    #[must_use]
    pub fn documents(&self) -> &[Evidence] {
        &self.documents
    }

    /// Select complete section subtrees and their ancestor introductions.
    /// # Errors
    /// Rejects unknown or duplicate passage IDs.
    pub fn select(&self, ids: &[usize]) -> Result<Vec<Evidence>, String> {
        let mut selected = std::collections::BTreeSet::new();
        let all: std::collections::BTreeMap<_, _> = self
            .documents
            .iter()
            .flat_map(|doc| &doc.passages)
            .map(|p| (p.id, p))
            .collect();
        for id in ids {
            if !selected.insert(*id) {
                return Err("duplicate selected passage".into());
            }
            if !all.contains_key(id) {
                return Err("unknown selected passage".into());
            }
            if !all[id].selectable {
                return Err(
                    "select body sections; ancestor headings are included automatically".into(),
                );
            }
        }
        for passage in all.values() {
            if passage.ancestors.iter().any(|id| ids.contains(id)) {
                selected.insert(passage.id);
            }
        }
        for id in ids {
            selected.extend(&all[id].ancestors);
        }
        let mut evidence = Vec::new();
        for doc in &self.documents {
            let mut doc = doc.clone();
            doc.omitted = doc
                .passages
                .iter()
                .filter(|p| !selected.contains(&p.id))
                .map(|p| p.span.clone())
                .collect();
            doc.passages.retain(|p| selected.contains(&p.id));
            if !doc.passages.is_empty() {
                evidence.push(doc);
            }
        }
        Ok(evidence)
    }

    /// Search eligible bytes with case-insensitive literal terms (OR semantics).
    /// Results rank by the number of distinct matching terms. No shell or regex runs.
    /// # Errors
    /// Rejects empty or oversized queries and invalid result limits.
    pub fn search(&self, query: &str, limit: usize) -> Result<Search, String> {
        let terms: std::collections::BTreeSet<_> =
            query.split_whitespace().map(str::to_lowercase).collect();
        if terms.is_empty() || query.len() > 512 || limit == 0 || limit > 256 {
            return Err("search requires a query of 1..512 bytes and limit of 1..256".into());
        }
        let mut hits: Vec<_> = self
            .documents
            .iter()
            .filter_map(|doc| {
                let score = match_score(&doc.passages, &terms);
                (score > 0).then_some((doc.id, score))
            })
            .collect();
        hits.sort_by_key(|&(id, score)| (std::cmp::Reverse(score), id));
        Ok(Search {
            query: query.into(),
            total_matches: hits.len(),
            documents: hits.into_iter().take(limit).map(|(id, _)| id).collect(),
        })
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Search {
    pub(crate) fn matching_sections<'a>(
        &self,
        corpus: &'a Corpus,
    ) -> impl ExactSizeIterator<Item = (usize, &'a Passage)> {
        let terms = self
            .query
            .split_whitespace()
            .map(str::to_lowercase)
            .collect();
        let mut hits = Vec::new();
        for &doc in &self.documents {
            for passage in corpus.documents[doc]
                .passages
                .iter()
                .filter(|p| p.selectable)
            {
                let score = match_score(std::slice::from_ref(passage), &terms);
                if score > 0 {
                    hits.push((std::cmp::Reverse(score), doc, passage));
                }
            }
        }
        hits.sort_by_key(|(score, _, _)| *score);
        hits.into_iter().map(|(_, doc, passage)| (doc, passage))
    }
}

fn match_score(passages: &[Passage], terms: &std::collections::BTreeSet<String>) -> usize {
    let text = passages
        .iter()
        .map(|p| p.text.to_lowercase())
        .collect::<Vec<_>>()
        .join("\n");
    terms
        .iter()
        .filter(|term| text.contains(term.as_str()))
        .count()
}

/// JSON boundary for native Python and JavaScript rule authors.
/// # Errors
/// Rejects invalid corpus JSON or search limits without returning empty success.
pub fn search_json(sources: &str, query: &str, limit: usize) -> Result<String, String> {
    let corpus = Corpus::new(serde_json::from_str(sources).map_err(|e| e.to_string())?)?;
    serde_json::to_string(
        &serde_json::json!({"corpus": corpus, "search": corpus.search(query, limit)?}),
    )
    .map_err(|e| e.to_string())
}

fn hash(bytes: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(bytes))
}

fn excluded_sections(source: &str) -> Vec<Range<usize>> {
    let mut headings = Vec::new();
    let mut current = None;
    for (event, span) in Parser::new(source).into_offset_iter() {
        match event {
            Event::Start(Tag::Heading { level, .. }) => {
                current = Some((level, span.start, String::new()));
            }
            Event::Text(text) | Event::Code(text) => {
                if let Some((_, _, title)) = &mut current {
                    title.push_str(&text);
                }
            }
            Event::End(TagEnd::Heading(_)) => {
                if let Some(heading) = current.take() {
                    headings.push(heading);
                }
            }
            _ => {}
        }
    }
    let mut excluded: Vec<Range<usize>> = Vec::new();
    for (i, (level, start, title)) in headings.iter().enumerate() {
        let word = title
            .split(|c: char| !c.is_alphanumeric())
            .next()
            .unwrap_or_default();
        if !word.eq_ignore_ascii_case("draft") && !word.eq_ignore_ascii_case("someday") {
            continue;
        }
        if excluded.last().is_some_and(|range| range.contains(start)) {
            continue;
        }
        let end = headings[i + 1..]
            .iter()
            .find(|(next, _, _)| next <= level)
            .map_or(source.len(), |(_, offset, _)| *offset);
        excluded.push(*start..end);
    }
    excluded
}

fn sections(source: &Source, excluded: &[Range<usize>], next_id: &mut usize) -> Vec<Passage> {
    let mut boundaries = vec![(0, 0)];
    if source.markdown {
        for (event, span) in Parser::new(&source.text).into_offset_iter() {
            if let Event::Start(Tag::Heading { level, .. }) = event {
                if span.start == 0 {
                    boundaries.clear();
                }
                boundaries.push((span.start, level as usize));
            }
        }
    }
    boundaries.push((source.text.len(), 0));
    let mut stack: Vec<(usize, usize)> = Vec::new();
    let mut passages = Vec::new();
    for pair in boundaries.windows(2) {
        let (start, level) = pair[0];
        let end = pair[1].0;
        while stack.last().is_some_and(|(rank, _)| *rank >= level) {
            stack.pop();
        }
        if excluded.iter().any(|range| range.contains(&start)) {
            continue;
        }
        if start >= end || source.text[start..end].trim().is_empty() {
            continue;
        }
        let id = *next_id;
        *next_id += 1;
        passages.push(Passage {
            id,
            ancestors: stack.iter().map(|(_, id)| *id).collect(),
            selectable: !source.markdown || has_body(&source.text[start..end]),
            span: start..end,
            text: source.text[start..end].into(),
        });
        stack.push((level, id));
    }
    passages
}

/// JSON boundary for selecting sections with the same host context expansion.
/// # Errors
/// Rejects invalid corpus JSON, unknown sections, and duplicate selections.
pub fn select_json(sources: &str, passages: &[usize]) -> Result<String, String> {
    let corpus = Corpus::new(serde_json::from_str(sources).map_err(|e| e.to_string())?)?;
    serde_json::to_string(&serde_json::json!({"corpus_digest": corpus.digest(), "evidence": corpus.select(passages)?})).map_err(|e| e.to_string())
}

fn has_body(text: &str) -> bool {
    let mut heading = false;
    for event in Parser::new(text) {
        match event {
            Event::Start(Tag::Heading { .. }) => heading = true,
            Event::End(TagEnd::Heading(_)) => heading = false,
            Event::Text(value) | Event::Code(value) if !heading && !value.trim().is_empty() => {
                return true;
            }
            _ => {}
        }
    }
    false
}
