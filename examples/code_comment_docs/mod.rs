//! Resolve documentation links from compiler declarations bound to source comments.
use omnicaliber_core::{
    execution::comments::DocumentationReferences,
    plugins::protocol::ExtractedComments,
    references::{ReferenceIndex, ReferenceKind, ReferenceResolver, Resolution, Target},
};
use serde::Deserialize;
use std::{collections::BTreeMap, ops::Range};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Inventory {
    pub(super) sources: BTreeMap<String, String>,
    documents: BTreeMap<String, Vec<Document>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    body: String,
    links: BTreeMap<String, String>,
    comment: Range<usize>,
    declaration: Range<usize>,
}

pub(super) struct SourceResolver<'a> {
    inventory: &'a Inventory,
    comments: BTreeMap<String, Vec<Range<usize>>>,
    source_length: usize,
    references: &'a ReferenceIndex,
}

impl Inventory {
    pub(super) fn for_extraction<'a>(
        &'a self,
        source: &str,
        extraction: &ExtractedComments,
        references: &'a ReferenceIndex,
    ) -> Result<SourceResolver<'a>, String> {
        let mut comments = BTreeMap::<_, Vec<_>>::new();
        for comment in extraction
            .comments
            .iter()
            .filter(|comment| comment.documentation)
        {
            let start = usize::try_from(comment.span.start).map_err(|e| e.to_string())?;
            let end = usize::try_from(comment.span.end).map_err(|e| e.to_string())?;
            if source.get(start..end).is_none() || start == end {
                return Err("invalid documentation comment span".into());
            }
            let body = comment
                .fragments
                .iter()
                .map(|fragment| fragment.text.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            comments
                .entry(normalize(&body))
                .or_default()
                .push(start..end);
        }
        Ok(SourceResolver {
            inventory: self,
            comments,
            source_length: source.len(),
            references,
        })
    }
}

impl SourceResolver<'_> {
    fn document(&self, body: &str, from: &Target) -> Result<&Document, String> {
        let normalized = normalize(body);
        let spans = self
            .comments
            .get(&normalized)
            .ok_or("documentation body lacks source coverage")?;
        let [span] = spans.as_slice() else {
            return Err("documentation body lacks unique source context".into());
        };
        let documents: Vec<_> = self
            .inventory
            .documents
            .get(&from.path)
            .into_iter()
            .flatten()
            .filter(|document| {
                normalize(&document.body) == normalized
                    && document.comment == *span
                    && document.declaration.start < document.declaration.end
                    && document.declaration.end <= self.source_length
            })
            .collect();
        let [document] = documents.as_slice() else {
            return Err("documentation comment lacks unique compiler declaration coverage".into());
        };
        Ok(document)
    }
}

impl DocumentationReferences for SourceResolver<'_> {
    fn validate(&self, body: &str, from: &Target) -> Result<(), String> {
        self.document(body, from).map(|_| ())
    }

    fn resolve(&self, body: &str, destination: &str, from: &Target) -> Resolution {
        let document = match self.document(body, from) {
            Ok(document) => document,
            Err(error) => return Resolution::Unavailable(error),
        };
        if let Some(target) = document.links.get(destination) {
            return Resolution::Resolved(Target {
                project: from.project.clone(),
                path: target.clone(),
                revision: from.revision.clone(),
            });
        }
        let path = destination.split(['?', '#']).next().unwrap_or_default();
        if std::path::Path::new(path)
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("md"))
        {
            return self
                .references
                .resolve(&ReferenceKind::File(destination.into()), from);
        }
        Resolution::Unavailable(format!(
            "Rustdoc did not resolve {destination:?}; rendered-relative paths and fragments require a rendered documentation inventory"
        ))
    }
}

// The extractor retains literal blank-line fragments; Rustdoc collapses their separators.
fn normalize(body: &str) -> String {
    let mut blank = false;
    body.trim()
        .lines()
        .filter(|line| {
            let previous = blank;
            blank = line.trim().is_empty();
            !(previous && blank)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "test fixtures")]
    use super::*;

    fn inventory() -> Inventory {
        Inventory {
            sources: BTreeMap::new(),
            documents: BTreeMap::from([(
                "src/lib.rs".into(),
                vec![Document {
                    body: "A link.\n\n[known](crate::Known)".into(),
                    links: BTreeMap::from([("crate::Known".into(), "rustdoc/crate/1".into())]),
                    comment: 0..40,
                    declaration: 40..80,
                }],
            )]),
        }
    }

    fn references() -> ReferenceIndex {
        ReferenceIndex::new(omnicaliber_core::references::Inventory {
            projects: vec![omnicaliber_core::references::Scope {
                name: "self".into(),
                complete: true,
            }],
            targets: vec![
                from(),
                Target {
                    project: "self".into(),
                    path: "docs/guide.md".into(),
                    revision: "checkout".into(),
                },
            ],
            reference_types: vec![],
        })
        .unwrap()
    }

    fn from() -> Target {
        Target {
            project: "self".into(),
            path: "src/lib.rs".into(),
            revision: "snapshot".into(),
        }
    }

    #[test]
    fn compiler_inventory_resolves_symbols_and_retains_unknowns() {
        let inventory = inventory();
        let references = references();
        let body = "A link.\n\n\n[known](crate::Known)";
        let resolver = SourceResolver {
            inventory: &inventory,
            comments: BTreeMap::from([(normalize(body), vec![0..40])]),
            source_length: 100,
            references: &references,
        };
        assert!(resolver.validate(body, &from()).is_ok());
        assert!(matches!(
            resolver.resolve(body, "crate::Known", &from()),
            Resolution::Resolved(_)
        ));
        assert!(matches!(
            resolver.resolve(body, "struct.Known.html", &from()),
            Resolution::Unavailable(_)
        ));
        assert!(resolver.validate("Uncovered docs", &from()).is_err());
    }

    #[test]
    fn identical_bodies_do_not_choose_a_symbol_context() {
        let inventory = inventory();
        let references = references();
        let body = "A link.\n\n[known](crate::Known)";
        let resolver = SourceResolver {
            inventory: &inventory,
            comments: BTreeMap::from([(normalize(body), vec![0..40, 80..120])]),
            source_length: 160,
            references: &references,
        };
        assert!(resolver.validate(body, &from()).is_err());
        assert!(matches!(
            resolver.resolve(body, "crate::Known", &from()),
            Resolution::Unavailable(_)
        ));
    }

    #[test]
    fn another_declarations_doc_attribute_cannot_supply_coverage() {
        let inventory = inventory();
        let references = references();
        let body = "A link.\n\n[known](crate::Known)";
        let resolver = SourceResolver {
            inventory: &inventory,
            comments: BTreeMap::from([(normalize(body), vec![80..120])]),
            source_length: 160,
            references: &references,
        };
        assert!(resolver.validate(body, &from()).is_err());
        assert!(matches!(
            resolver.resolve(body, "crate::Known", &from()),
            Resolution::Unavailable(_)
        ));
    }
    #[test]
    fn markdown_links_resolve_against_the_current_checkout() {
        let mut inventory = inventory();
        let references = references();
        let body = "See [guide](../docs/guide.md).";
        inventory.documents.get_mut("src/lib.rs").unwrap()[0].body = body.into();
        let resolver = SourceResolver {
            inventory: &inventory,
            comments: BTreeMap::from([(normalize(body), vec![0..40])]),
            source_length: 100,
            references: &references,
        };
        let Resolution::Resolved(target) = resolver.resolve(body, "../docs/guide.md", &from())
        else {
            panic!("current-checkout document should resolve");
        };
        assert_eq!(target.path, "docs/guide.md");
        assert_eq!(target.revision, "checkout");
        assert!(matches!(
            resolver.resolve(body, "../docs/missing.md", &from()),
            Resolution::Missing(_)
        ));
        assert!(matches!(
            resolver.resolve(body, "../docs/guide.md#unknown", &from()),
            Resolution::Unavailable(_)
        ));
    }
}
