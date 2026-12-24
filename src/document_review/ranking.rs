//! Local section ranking for approved-document review.
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::OnceLock,
};

use serde_json::json;

use super::{Cancellation, Corpus, Evaluation, Policy, SelectedClaim};

pub(super) struct Retrieval<'a> {
    corpus: &'a Corpus,
    policy: &'a Policy,
    claims: &'a [SelectedClaim],
    index: OnceLock<Result<Option<Index>, String>>,
}

impl<'a> Retrieval<'a> {
    pub(super) fn new(corpus: &'a Corpus, policy: &'a Policy, claims: &'a [SelectedClaim]) -> Self {
        Self {
            corpus,
            policy,
            claims,
            index: OnceLock::new(),
        }
    }

    pub(super) fn select(
        &self,
        evaluation: &mut Evaluation,
        cancel: &Cancellation,
    ) -> Result<(), String> {
        let limit = self.policy.context_bytes;
        let index = self
            .index
            .get_or_init(|| {
                let docs = self.corpus.documents();
                if self.policy.whole_corpus
                    && docs
                        .iter()
                        .flat_map(|doc| &doc.passages)
                        .map(|p| p.text.len())
                        .sum::<usize>()
                        <= limit
                    && serde_json::to_vec(docs)
                        .map_err(|error| error.to_string())?
                        .len()
                        <= limit
                {
                    return Ok(None);
                }
                Index::build(self.corpus, self.claims, cancel).map(Some)
            })
            .as_ref()
            .map_err(Clone::clone)?;
        let Some(index) = index else {
            evaluation.evidence = self.corpus.documents().to_vec();
            evaluation.complete_corpus = true;
            return Ok(());
        };
        let ranked = index.rank(&evaluation.claim, cancel)?;
        if ranked.is_empty() {
            evaluation
                .trace
                .push(json!({"stage":"local-retrieval", "matching_sections":0}));
        }
        let mut ids = Vec::new();
        for &(id, score) in ranked.iter().take(2) {
            if score < ranked[0].1 {
                break;
            }
            ids.push(id);
            let evidence = self.corpus.select(&ids)?;
            let bytes = serde_json::to_vec(&evidence)
                .map_err(|e| e.to_string())?
                .len();
            evaluation.trace.push(json!({"stage":"local-retrieval", "passage":id,
                "score":score,"matching_sections":ranked.len(),"combined_bytes":bytes,"accepted":bytes<=limit}));
            if bytes > limit {
                if ids.len() == 1 {
                    return Err(
                        "highest ranked evidence exceeds context limit; nothing truncated".into(),
                    );
                }
                break;
            }
            evaluation.evidence = evidence;
        }
        evaluation.complete_corpus = evaluation.evidence.len() == self.corpus.documents().len()
            && evaluation.evidence.iter().all(|doc| doc.omitted.is_empty());
        Ok(())
    }
}

fn terms(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split(|c: char| !c.is_alphanumeric() && !matches!(c, '-' | '_' | '.'))
        .map(|word| word.trim_matches('.'))
        .filter(|word| word.chars().any(char::is_alphanumeric))
        .map(str::to_lowercase)
        .filter(|word| {
            !matches!(
                word.as_str(),
                "a" | "an"
                    | "the"
                    | "and"
                    | "or"
                    | "to"
                    | "of"
                    | "for"
                    | "with"
                    | "in"
                    | "on"
                    | "is"
                    | "are"
                    | "it"
                    | "this"
                    | "that"
                    | "can"
                    | "will"
                    | "be"
                    | "as"
                    | "by"
                    | "from"
                    | "its"
            )
        })
}

#[derive(Default)]
struct Term {
    counts: BTreeMap<usize, u32>,
    headings: BTreeSet<usize>,
    successors: BTreeMap<String, BTreeSet<usize>>,
}

struct Index {
    terms: BTreeMap<String, Term>,
    lengths: BTreeMap<usize, f64>,
    section_count: f64,
    scoped: BTreeSet<usize>,
}

impl Index {
    fn build(
        corpus: &Corpus,
        claims: &[SelectedClaim],
        cancel: &Cancellation,
    ) -> Result<Self, String> {
        let mut vocabulary = BTreeMap::<String, Term>::new();
        for claim in claims {
            let mut words = terms(&claim.claim.text).peekable();
            while let Some(word) = words.next() {
                let term = vocabulary.entry(word).or_default();
                if let Some(next) = words.peek() {
                    term.successors.entry(next.clone()).or_default();
                }
            }
        }
        let mut lengths = BTreeMap::new();
        let mut scoped = BTreeSet::new();
        for doc in corpus.documents() {
            let scope = doc.scope.to_lowercase();
            for section in doc.passages.iter().filter(|p| p.selectable) {
                if cancel.cancelled() {
                    return Err("review cancelled".into());
                }
                let mut length = 0;
                let mut words = terms(&section.text).peekable();
                while let Some(word) = words.next() {
                    length += 1;
                    if length % 1024 == 0 && cancel.cancelled() {
                        return Err("review cancelled".into());
                    }
                    if let Some(term) = vocabulary.get_mut(&word) {
                        *term.counts.entry(section.id).or_default() += 1;
                        if let Some(hits) =
                            words.peek().and_then(|next| term.successors.get_mut(next))
                        {
                            hits.insert(section.id);
                        }
                    }
                }
                if let Some(title) = corpus.titles.get(&section.id) {
                    let name = title.trim().to_lowercase();
                    if name.split_whitespace().nth(1).is_some() && scope.contains(&name) {
                        scoped.insert(section.id);
                    }
                    for word in terms(title) {
                        if let Some(term) = vocabulary.get_mut(&word) {
                            term.headings.insert(section.id);
                        }
                    }
                }
                lengths.insert(section.id, length);
            }
        }
        let section_count =
            f64::from(u32::try_from(lengths.len()).map_err(|_| "too many sections")?);
        let average = f64::from(lengths.values().sum::<u32>()) / section_count.max(1.0);
        let lengths = lengths
            .into_iter()
            .map(|(id, n)| (id, f64::from(n) / average.max(1.0)))
            .collect();
        Ok(Self {
            terms: vocabulary,
            lengths,
            section_count,
            scoped,
        })
    }

    fn rank(&self, claim: &str, cancel: &Cancellation) -> Result<Vec<(usize, f64)>, String> {
        let mut scores = BTreeMap::new();
        let words = terms(claim).collect::<Vec<_>>();
        for pair in words.windows(2).collect::<BTreeSet<_>>() {
            for &id in &self.terms[&pair[0]].successors[&pair[1]] {
                *scores.entry(id).or_insert(0.0) += 3.0;
            }
        }
        for word in words.into_iter().collect::<BTreeSet<_>>() {
            if cancel.cancelled() {
                return Err("review cancelled".into());
            }
            let term = &self.terms[&word];
            let frequency =
                f64::from(u32::try_from(term.counts.len()).map_err(|_| "too many matches")?);
            let idf = ((self.section_count + 1.0) / (frequency + 0.5)).ln();
            let weight = if word.starts_with("--") || word.contains(['_', '.']) {
                3.0
            } else {
                1.0
            };
            for (&id, &hits) in &term.counts {
                let length = self.lengths[&id];
                let tf = f64::from(hits);
                let heading = if term.headings.contains(&id) {
                    2.0
                } else {
                    1.0
                };
                *scores.entry(id).or_insert(0.0_f64) +=
                    weight * heading * idf * tf * 2.2 / (tf + 1.2 * (0.25 + 0.75 * length));
            }
        }
        for (id, score) in &mut scores {
            if self.scoped.contains(id) {
                *score *= 2.0;
            }
        }
        let mut ranked: Vec<_> = scores.into_iter().collect();
        ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        Ok(ranked)
    }
}
