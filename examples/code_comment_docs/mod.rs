//! Resolve documentation links from compiler declarations bound to source comments.
use omnicaliber_core::{
    execution::comments::DocumentationReferences,
    plugins::protocol::ExtractedComments,
    references::{ArtifactRef, ReferenceIndex, ReferenceKind, ReferenceResolver, Resolution},
};
use omnicaliber_syntax::{Owner, rust_documentation};
use serde::Deserialize;
use std::{collections::BTreeMap, ops::Range};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Inventory {
    pub(super) sources: BTreeMap<String, String>,
    declarations: BTreeMap<String, Vec<Declaration>>,
}

/// A compiler-documented item: Rustdoc's body and resolved links at its original span.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Declaration {
    body: String,
    links: BTreeMap<String, String>,
    span: Range<usize>,
    module: bool,
}

/// A source comment bound to exactly one compiler declaration.
struct Document {
    body: String,
    links: BTreeMap<String, String>,
    comment: Range<usize>,
    declaration: Range<usize>,
}

pub(super) struct SourceResolver<'a> {
    documents: Vec<Document>,
    comments: BTreeMap<String, Vec<Range<usize>>>,
    source_length: usize,
    references: &'a ReferenceIndex,
}

/// Bind each documentation comment to the compiler declaration at its syntactic
/// owner's span with the same normalized body. A comment whose owner matches no
/// declaration, or several, stays unbound, so it cannot borrow another item's
/// `#[doc]` coverage.
fn bind(source: &str, declarations: &[Declaration]) -> Result<Vec<Document>, String> {
    let mut bound = Vec::new();
    for documentation in rust_documentation(source)? {
        let body = normalize(&documentation.body);
        let matches: Vec<_> = declarations
            .iter()
            .filter(|declaration| {
                let owns = match &documentation.owner {
                    Owner::File => {
                        declaration.module
                            && declaration.span.start == 0
                            && source
                                .get(declaration.span.end..)
                                .is_some_and(|rest| rest.trim().is_empty())
                    }
                    Owner::Item(item) => declaration.span == *item,
                };
                owns && normalize(&declaration.body) == body
            })
            .collect();
        if let [declaration] = matches.as_slice() {
            bound.push(Document {
                body: declaration.body.clone(),
                links: declaration.links.clone(),
                comment: documentation.comment,
                declaration: declaration.span.clone(),
            });
        }
    }
    Ok(bound)
}

impl Inventory {
    pub(super) fn for_extraction<'a>(
        &self,
        path: &str,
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
            documents: bind(
                source,
                self.declarations.get(path).map_or(&[], Vec::as_slice),
            )?,
            comments,
            source_length: source.len(),
            references,
        })
    }
}

impl SourceResolver<'_> {
    fn document(&self, body: &str) -> Result<&Document, String> {
        let normalized = normalize(body);
        let spans = self
            .comments
            .get(&normalized)
            .ok_or("documentation body lacks source coverage")?;
        let [span] = spans.as_slice() else {
            return Err("documentation body lacks unique source context".into());
        };
        let documents: Vec<_> = self
            .documents
            .iter()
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
    fn validate(&self, body: &str, _from: &ArtifactRef) -> Result<(), String> {
        self.document(body).map(|_| ())
    }

    fn resolve(&self, body: &str, destination: &str, from: &ArtifactRef) -> Resolution {
        let document = match self.document(body) {
            Ok(document) => document,
            Err(error) => return Resolution::Unavailable(error),
        };
        if let Some(target) = document.links.get(destination) {
            return Resolution::Resolved(ArtifactRef {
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

    fn documents() -> Vec<Document> {
        vec![Document {
            body: "A link.\n\n[known](crate::Known)".into(),
            links: BTreeMap::from([("crate::Known".into(), "rustdoc/crate/1".into())]),
            comment: 0..40,
            declaration: 40..80,
        }]
    }

    fn declaration(source: &str, item: &str, body: &str) -> Declaration {
        let start = source.find(item).unwrap();
        Declaration {
            body: body.into(),
            links: BTreeMap::from([("`Known`".into(), "rustdoc/self/1".into())]),
            span: start..start + item.len(),
            module: false,
        }
    }

    #[test]
    fn attributes_do_not_replace_the_documented_declaration() {
        let source = "/// See [`Known`].\n#[derive(Clone)]\nstruct Known;\n";
        let bound = bind(
            source,
            &[declaration(source, "struct Known;", "See [`Known`].")],
        )
        .unwrap();
        let [document] = bound.as_slice() else {
            panic!("expected one binding");
        };
        assert_eq!(document.comment.start, 0);
        assert_eq!(document.declaration.start, source.find("struct").unwrap());
    }

    #[test]
    fn disabled_comment_cannot_borrow_doc_attribute_coverage() {
        let source = "#[doc = \"See [`Known`].\"]\nstruct Enabled;\n/// See [`Known`].\n#[cfg(any())]\nstruct Disabled;\n";
        let bound = bind(
            source,
            &[declaration(source, "struct Enabled;", "See [`Known`].")],
        )
        .unwrap();
        assert!(bound.is_empty());
    }

    #[test]
    fn inner_docs_bind_to_the_module() {
        let source = "mod inner {\n//! See [`Known`].\nstruct Known;\n}\n";
        let mut module = declaration(source, &source[..source.len() - 1], "See [`Known`].");
        module.module = true;
        let bound = bind(source, &[module]).unwrap();
        assert_eq!(bound.len(), 1);
        assert_eq!(bound[0].declaration.start, 0);
    }

    fn references() -> ReferenceIndex {
        ReferenceIndex::new(omnicaliber_core::references::Inventory {
            projects: vec![omnicaliber_core::references::Scope {
                name: "self".into(),
                complete: true,
                heading_anchors: None,
                line_links: false,
                site_routes: Vec::new(),
            }],
            targets: vec![
                from(),
                ArtifactRef {
                    project: "self".into(),
                    path: "docs/guide.md".into(),
                    revision: "checkout".into(),
                },
            ],
            symlinks: vec![],
            reference_types: vec![],
        })
        .unwrap()
    }

    fn from() -> ArtifactRef {
        ArtifactRef {
            project: "self".into(),
            path: "src/lib.rs".into(),
            revision: "snapshot".into(),
        }
    }

    #[test]
    fn compiler_inventory_resolves_symbols_and_retains_unknowns() {
        let references = references();
        let body = "A link.\n\n\n[known](crate::Known)";
        let resolver = SourceResolver {
            documents: documents(),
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
        let references = references();
        let body = "A link.\n\n[known](crate::Known)";
        let resolver = SourceResolver {
            documents: documents(),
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
        let references = references();
        let body = "A link.\n\n[known](crate::Known)";
        let resolver = SourceResolver {
            documents: documents(),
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
        let references = references();
        let body = "See [guide](../docs/guide.md).";
        let mut documents = documents();
        documents[0].body = body.into();
        let resolver = SourceResolver {
            documents,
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
