//! Resolve file and symbolic references against an explicit, immutable inventory.
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
};

use globset::GlobSet;
use regex::Regex;
use serde::Deserialize;

pub use crate::artifacts::evidence::ArtifactRef;
use crate::artifacts::{
    markdown::{Document, LinkKind, Node, NodeId, NodeKind, Syntax, mdx},
    text::original_span,
};

mod fragments;
mod overlay;
mod symlinks;
use fragments::{Current, Facts, Fragments, Match};
pub use fragments::{HeadingAnchors, TargetSource};
pub use overlay::ReferenceOverlay;
use symlinks::Symlinks;
pub use symlinks::{Symlink, SymlinkTarget};

/// A configured reference type. Its captures are either identifiers that
/// `definitions` maps to files, or file paths that resolve from `paths_from`.
/// Exactly one of the two is set.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReferenceType {
    /// Rule-defined namespace for identifiers.
    pub name: String,
    /// Regex with a named `id` capture and optional `project` capture.
    pub references: String,
    /// Regex over project-relative paths with a named `id` capture.
    #[serde(default)]
    pub definitions: Option<String>,
    /// Read each capture as a file path, starting from this directory.
    #[serde(default)]
    pub paths_from: Option<PathBase>,
    /// Globs for the project-relative paths of the documents to search, or every
    /// document when absent. They have the syntax of a configuration override's
    /// `files`.
    #[serde(default)]
    pub documents: Option<Vec<String>>,
    /// Whether to recognize references in inline code.
    #[serde(default = "yes")]
    pub inline_code: bool,
    /// Whether to recognize references in fenced and indented code blocks.
    #[serde(default)]
    pub code_blocks: bool,
}

/// The directory that a path reference starts from. With either one, a leading
/// `/` means the project root.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PathBase {
    /// The directory of the referring document, as for a Markdown link.
    Document,
    /// The project root.
    Project,
}

const fn yes() -> bool {
    true
}

/// A declared project scope. Incomplete scopes never prove absence or uniqueness.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scope {
    /// Unique project namespace.
    pub name: String,
    /// Whether every possible target in this scope has been supplied.
    pub complete: bool,
    /// How headings become anchors. Without it, fragments in Markdown files are
    /// unavailable.
    #[serde(default)]
    pub heading_anchors: Option<HeadingAnchors>,
    /// Whether fragments such as `#L10` name lines. Without it, they are
    /// unavailable.
    #[serde(default)]
    pub line_links: bool,
    /// Published URL prefixes that serve Markdown pages in this project.
    #[serde(default)]
    pub site_routes: Vec<SiteRoute>,
}

/// A directory of Markdown sources mounted at a site path.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SiteRoute {
    /// Absolute URL path with a trailing slash.
    pub prefix: String,
    /// Canonical project-relative directory, or `.` for the project root.
    pub source: String,
    /// File suffixes without leading dots.
    #[serde(default = "markdown_extensions")]
    pub extensions: Vec<String>,
    /// Project-relative file serving the prefix itself.
    #[serde(default)]
    pub landing_page: Option<String>,
}

fn markdown_extensions() -> Vec<String> {
    vec!["md".into()]
}

impl Scope {
    fn validate_routes(&self) -> Result<(), String> {
        let mut prefixes = BTreeSet::new();
        for route in &self.site_routes {
            let prefix = &route.prefix;
            if prefix != "/"
                && !prefix
                    .strip_prefix('/')
                    .and_then(|path| path.strip_suffix('/'))
                    .is_some_and(|path| canonical(path) && !path.contains(['?', '#']))
            {
                return Err(format!(
                    "invalid site route prefix {prefix:?}, expected / or /path/"
                ));
            }
            if !prefixes.insert(prefix) {
                return Err(format!("duplicate site route prefix {prefix:?}"));
            }
            let mut extensions = BTreeSet::new();
            if route.extensions.is_empty()
                || route.extensions.iter().any(|ext| {
                    ext.is_empty()
                        || !ext.bytes().all(|b| b.is_ascii_alphanumeric())
                        || !extensions.insert(ext)
                })
            {
                return Err(format!("invalid site route extensions for {prefix:?}"));
            }
            if let Some(page) = &route.landing_page
                && !canonical(page)
            {
                return Err(format!("invalid site route landing page {page:?}"));
            }
            if route.source != "." && !canonical(&route.source) {
                return Err(format!("invalid site route source {:?}", route.source));
            }
        }
        Ok(())
    }

    fn page_candidates(&self, path: &str) -> Option<Vec<String>> {
        if self.site_routes.is_empty() || !path.starts_with('/') {
            return None;
        }
        let path = format!("/{}/", normalize(path)?);
        let route = self
            .site_routes
            .iter()
            .filter(|route| path.starts_with(&route.prefix))
            .max_by_key(|route| route.prefix.len())?;
        let rest = path[route.prefix.len()..].trim_end_matches('/');
        if rest.rsplit('/').next()?.contains('.') {
            return None;
        }
        if rest.is_empty()
            && let Some(page) = &route.landing_page
        {
            return Some(vec![page.clone()]);
        }
        let mut paths = Vec::new();
        let page = format!("{}/{rest}", route.source);
        for extension in &route.extensions {
            if !rest.is_empty() {
                paths.push(format!("{page}.{extension}"));
            }
            paths.push(format!("{page}/index.{extension}"));
        }
        Some(paths)
    }
}

/// Portable inventory. Loading it performs no network or filesystem access.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Inventory {
    /// Projects whose targets this inventory describes.
    pub projects: Vec<Scope>,
    /// Targets with revisions; duplicate paths are invalid.
    pub targets: Vec<ArtifactRef>,
    /// Symlinks inside the projects. Each is another path to its target, not a
    /// target itself.
    #[serde(default)]
    pub symlinks: Vec<Symlink>,
    /// Rule-defined reference types with path-based definition strategies.
    pub reference_types: Vec<ReferenceType>,
}

/// A reference's interpretation, independent of its spelling and location.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReferenceKind {
    /// File path relative to the referring file, or project-root relative with `/`.
    File(String),
    /// Literal file path that a configured reference type captured. Unlike a link
    /// destination, it has no percent escapes, query, or fragment.
    Path {
        /// Name of the configured pattern that captured the path.
        reference_type: String,
        /// Path as written.
        path: String,
        /// Where a path without a leading `/` starts.
        base: PathBase,
        /// Explicit project, or the referring project's namespace.
        project: Option<String>,
    },
    /// Identifier in a configured reference type, optionally qualified by project.
    Symbol {
        /// Reference type name.
        reference_type: String,
        /// Exact identifier captured by the reference type; no numeric normalization.
        id: String,
        /// Explicit project, or the referring project's namespace.
        project: Option<String>,
    },
}

/// An occurrence anchored to the referring document's original UTF-8 source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reference {
    /// Meaning of the occurrence.
    pub kind: ReferenceKind,
    /// Source envelope. For a Markdown link, this includes the full link syntax.
    /// For a configured reference type, it is the captured path, or the whole
    /// match of an identifier.
    pub span: Range<usize>,
    /// Whether the occurrence shows its target in place, as a Markdown image does.
    /// A directory can't be shown in place.
    pub image: bool,
    /// Whether the occurrence is in a comment in an MDX document's JavaScript.
    pub in_comment: bool,
}

/// The code that a pattern reads besides prose.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CodeText {
    /// Inline code. The pattern sees its backticks.
    pub inline: bool,
    /// Fenced and indented blocks. The pattern sees one line of content at a
    /// time, never a fence or its info string.
    pub blocks: bool,
}

/// Resolution distinguishes invalid references from incomplete execution.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Resolution {
    /// Exactly one target exists in a complete scope.
    Resolved(ArtifactRef),
    /// The reference names a directory that holds a file or symlink in a complete
    /// scope. A directory has no content, so it is never an `ArtifactRef`.
    Directory {
        /// The project that contains the directory.
        project: String,
        /// Project-relative path without a trailing slash. The project root is
        /// the empty path.
        path: String,
    },
    /// No target exists in a complete scope.
    Missing(String),
    /// The target file exists, but has nothing that the link's fragment names.
    MissingFragment(String),
    /// Multiple definitions claim the same identifier.
    Ambiguous(Vec<ArtifactRef>),
    /// The required scope or resolution capability is unavailable.
    Unavailable(String),
}

/// Extension point for applications with their own reference storage or strategies.
pub trait ReferenceResolver {
    /// Resolve using the referring artifact's namespace and relative path.
    fn resolve(&self, reference: &ReferenceKind, from: &ArtifactRef) -> Resolution;
}

/// A rule-defined reference pattern, independent of target storage or resolution.
/// Feed its extracted occurrences to any `ReferenceResolver`.
pub struct ReferencePattern {
    name: String,
    references: Regex,
    code: CodeText,
    /// Where captured paths start, or `None` when captures are identifiers.
    paths_from: Option<PathBase>,
}

impl ReferencePattern {
    /// Compile a named pattern with an `id` capture and optional `project` capture.
    ///
    /// # Errors
    /// Rejects an empty type name, invalid regex, or missing named `id` capture.
    pub fn new(name: &str, pattern: &str, code: CodeText) -> Result<Self, String> {
        if name.is_empty() {
            return Err("reference type names must be nonempty".into());
        }
        Ok(Self {
            name: name.into(),
            references: capture_regex(pattern)?,
            code,
            paths_from: None,
        })
    }

    /// Compile a named pattern whose `id` capture is a file path.
    ///
    /// # Errors
    /// Rejects what [`Self::new`] rejects, and a `project` capture with
    /// [`PathBase::Document`], because the document is in only one project.
    pub fn paths(
        name: &str,
        pattern: &str,
        code: CodeText,
        base: PathBase,
    ) -> Result<Self, String> {
        let pattern = Self::new(name, pattern, code)?;
        if base == PathBase::Document
            && pattern
                .references
                .capture_names()
                .any(|name| name == Some("project"))
        {
            return Err(format!(
                "reference type {name:?} can't capture a project when paths start from the document"
            ));
        }
        Ok(Self {
            paths_from: Some(base),
            ..pattern
        })
    }

    /// Extract this reference type with source spans, without requiring an inventory.
    #[must_use]
    pub fn extract(&self, document: &Document<'_>) -> Vec<Reference> {
        let mut result = Vec::new();
        for (id, node) in document.nodes().iter().enumerate() {
            self.extract_node(document, id, node, &mut |reference, _, _| {
                result.push(reference);
            });
        }
        result
    }

    fn extract_node(
        &self,
        document: &Document<'_>,
        id: NodeId,
        node: &Node<'_>,
        emit: &mut impl FnMut(Reference, Range<usize>, Range<usize>),
    ) {
        let spans = match node.kind() {
            NodeKind::Text(_) => vec![node.span()],
            NodeKind::Code(_) if self.code.inline => vec![node.span()],
            NodeKind::CodeBlock(_) if self.code.blocks => code_lines(document, id),
            _ => return,
        };
        let mut parent = node.parent();
        while let Some(id) = parent {
            let ancestor = &document.nodes()[id];
            if ancestor.kind().excludes_text() {
                return;
            }
            // The destination says which file a link means, and it can be in
            // another repository.
            if self.paths_from.is_some()
                && matches!(ancestor.kind(), NodeKind::Link(_) | NodeKind::Image(_))
            {
                return;
            }
            parent = ancestor.parent();
        }
        for span in spans {
            self.extract_span(document, span, emit);
        }
    }

    fn extract_span(
        &self,
        document: &Document<'_>,
        span: Range<usize>,
        emit: &mut impl FnMut(Reference, Range<usize>, Range<usize>),
    ) {
        let source = &document.source()[span.clone()];
        for captures in self.references.captures_iter(source) {
            if let (Some(whole), Some(id)) = (captures.get(0), captures.name("id")) {
                if id.is_empty() {
                    continue;
                }
                let project = captures.name("project").map(|m| m.as_str().into());
                let (kind, found) = match self.paths_from {
                    // A pattern often has to match the text around a path.
                    Some(base) => (
                        ReferenceKind::Path {
                            reference_type: self.name.clone(),
                            path: id.as_str().into(),
                            base,
                            project,
                        },
                        id,
                    ),
                    // Without its prefix, an identifier such as `0001` says little.
                    None => (
                        ReferenceKind::Symbol {
                            reference_type: self.name.clone(),
                            id: id.as_str().into(),
                            project,
                        },
                        whole,
                    ),
                };
                emit(
                    Reference {
                        kind,
                        span: span.start + found.start()..span.start + found.end(),
                        image: false,
                        in_comment: false,
                    },
                    span.start + whole.start()..span.start + whole.end(),
                    span.start + id.start()..span.start + id.end(),
                );
            }
        }
    }
}

/// A reference type's pattern and the documents that it applies to.
struct ScopedPattern {
    pattern: ReferencePattern,
    /// Every document when absent.
    documents: Option<GlobSet>,
    /// Documents that match through a symlink instead of their own path.
    linked: BTreeSet<ArtifactRef>,
}

impl ScopedPattern {
    fn new(config: &ReferenceType) -> Result<Self, String> {
        let ReferenceType {
            name,
            references,
            inline_code,
            code_blocks,
            ..
        } = config;
        let code = CodeText {
            inline: *inline_code,
            blocks: *code_blocks,
        };
        let pattern = match (&config.definitions, config.paths_from) {
            (Some(_), None) => ReferencePattern::new(name, references, code)?,
            (None, Some(base)) => ReferencePattern::paths(name, references, code, base)?,
            _ => {
                return Err(format!(
                    "reference type {name:?} requires either definitions or paths_from"
                ));
            }
        };
        let documents = match config.documents.as_deref() {
            Some([]) => {
                return Err(format!(
                    "reference type {name:?} has an empty documents list"
                ));
            }
            // It would match a literal `!`, and so do nothing.
            Some(globs) if globs.iter().any(|glob| glob.starts_with('!')) => {
                return Err(format!(
                    "reference type {name:?}: documents: negated patterns are not supported"
                ));
            }
            Some(globs) => Some(
                crate::config::patterns(globs)
                    .map_err(|error| format!("reference type {name:?}: documents: {error}"))?,
            ),
            None => None,
        };
        Ok(Self {
            pattern,
            documents,
            linked: BTreeSet::new(),
        })
    }

    fn applies_to(&self, document: &ArtifactRef) -> bool {
        self.documents
            .as_ref()
            .is_none_or(|globs| globs.is_match(&document.path) || self.linked.contains(document))
    }
}

/// Reusable index built once for a declared inventory snapshot.
pub struct ReferenceIndex {
    scopes: BTreeMap<String, Scope>,
    fragments: Fragments,
    paths: BTreeMap<(String, String), ArtifactRef>,
    /// Files that define each identifier. A file that several paths reach, through
    /// symlinks, counts once.
    symbols: BTreeMap<(String, String, String), BTreeSet<ArtifactRef>>,
    symlinks: Symlinks,
    /// Why an identifier is unavailable, even when another path defines it: the
    /// path of a symlink that can't be followed also defines it.
    unfollowed: BTreeMap<(String, String, String), String>,
    /// Why a project's paths through symlinks weren't all matched, by project.
    unexpanded: BTreeMap<String, String>,
    reference_types: Vec<ScopedPattern>,
}

impl ReferenceIndex {
    /// Validate and index all targets, including targets that will not be linted.
    ///
    /// # Errors
    /// Rejects invalid regexes/captures, duplicate project, reference type, and path identities,
    /// undeclared projects, empty revisions, noncanonical paths, and a symlink
    /// whose path is also a target or another symlink.
    pub fn new(inventory: Inventory) -> Result<Self, String> {
        let mut index = Self {
            scopes: BTreeMap::new(),
            fragments: Fragments::default(),
            paths: BTreeMap::new(),
            symbols: BTreeMap::new(),
            symlinks: Symlinks::default(),
            unfollowed: BTreeMap::new(),
            unexpanded: BTreeMap::new(),
            reference_types: Vec::new(),
        };
        for scope in inventory.projects {
            scope.validate_routes()?;
            if scope.name.is_empty() || index.scopes.insert(scope.name.clone(), scope).is_some() {
                return Err("project namespaces must be nonempty and unique".into());
            }
        }
        for target in inventory.targets {
            if !index.scopes.contains_key(&target.project) || target.revision.is_empty() {
                return Err("targets require a declared project and nonempty revision".into());
            }
            if !canonical(&target.path) {
                return Err(format!("noncanonical target path: {}", target.path));
            }
            if index
                .paths
                .insert((target.project.clone(), target.path.clone()), target)
                .is_some()
            {
                return Err("duplicate target path in project".into());
            }
        }
        for symlink in inventory.symlinks {
            if !index.scopes.contains_key(&symlink.project) {
                return Err("symlinks require a declared project".into());
            }
            let key = (symlink.project.clone(), symlink.path.clone());
            if index.paths.contains_key(&key) {
                return Err(format!("symlink is also a target: {}", symlink.path));
            }
            index.symlinks.insert(symlink)?;
        }
        let mut definitions = Vec::new();
        for config in inventory.reference_types {
            if config.name.is_empty() || index.reference_type(&config.name).is_some() {
                return Err("reference type names must be nonempty and unique".into());
            }
            index.reference_types.push(ScopedPattern::new(&config)?);
            if let Some(pattern) = &config.definitions {
                definitions.push((config.name, capture_regex(pattern)?));
            }
        }
        index.define(&definitions)?;
        index.link_documents()?;
        Ok(index)
    }

    /// Find the documents that each `documents` list matches through a symlink.
    ///
    /// # Errors
    /// Rejects a project with too many paths through symlinks, because a document
    /// that should be checked could be left out.
    fn link_documents(&mut self) -> Result<(), String> {
        let mut linked = vec![BTreeSet::new(); self.reference_types.len()];
        if self.reference_types.iter().all(|t| t.documents.is_none()) {
            return Ok(());
        }
        let incomplete = self.visit_symlink_paths(|target, path| {
            for (scoped, linked) in self.reference_types.iter().zip(&mut linked) {
                if scoped.documents.as_ref().is_some_and(|g| g.is_match(path)) {
                    linked.insert(target.clone());
                }
            }
        });
        if let Some(reason) = incomplete.into_values().next() {
            return Err(format!("documents can't be matched: {reason}"));
        }
        for (scoped, linked) in self.reference_types.iter_mut().zip(linked) {
            scoped.linked = linked;
        }
        Ok(())
    }

    /// Read the files that link fragments name from `source`. Without one, only
    /// fragments in the document that [`Self::within`] names can be checked.
    #[must_use]
    pub fn with_source(mut self, source: Box<dyn TargetSource>) -> Self {
        self.fragments.set_source(source);
        self
    }

    /// Resolve references from `from`, whose content is `source`. Fragments in
    /// that file are checked against this content, which can differ from the
    /// stored file, as when a fix is validated.
    #[must_use]
    pub fn within<'a>(&'a self, from: &'a ArtifactRef, source: &'a str) -> DocumentResolver<'a> {
        DocumentResolver {
            index: self,
            current: Current {
                from,
                source,
                facts: Facts::default(),
            },
        }
    }

    /// Record the identifiers that each path defines, including paths through
    /// symlinks.
    fn define(&mut self, definitions: &[(String, Regex)]) -> Result<(), String> {
        if definitions.is_empty() {
            return Ok(());
        }
        let (symbols, unfollowed) = (&mut self.symbols, &mut self.unfollowed);
        let mut visit = |project: &str, path: &str, file: Result<&ArtifactRef, String>| {
            for (name, pattern) in definitions {
                let Some(id) = defined(pattern, path)? else {
                    continue;
                };
                let key = (project.to_owned(), name.clone(), id);
                match &file {
                    Ok(target) => {
                        symbols.entry(key).or_default().insert((*target).clone());
                    }
                    Err(failure) => {
                        unfollowed.entry(key).or_insert_with(|| failure.clone());
                    }
                }
            }
            Ok(())
        };
        for target in self.paths.values() {
            visit(&target.project, &target.path, Ok(target))?;
        }
        self.unexpanded =
            self.symlinks
                .visit_aliases(&self.paths, symlinks::Limit::PROJECT, visit)?;
        Ok(())
    }

    /// Visit each path through symlinks to a target, as the target and the other
    /// project-relative path. Returns why paths are left out, by project, when a
    /// project has too many.
    pub fn visit_symlink_paths(
        &self,
        mut visit: impl FnMut(&ArtifactRef, &str),
    ) -> BTreeMap<String, String> {
        let visited =
            self.symlinks
                .visit_aliases(&self.paths, symlinks::Limit::PROJECT, |_, path, file| {
                    if let Ok(target) = file {
                        visit(target, path);
                    }
                    Ok(())
                });
        visited.unwrap_or_default()
    }

    /// A file or symlink below `path`, if the inventory has one. Git doesn't
    /// record empty directories, so any other directory is absent from a checkout.
    fn first_below(&self, project: &str, path: &str) -> Option<&str> {
        first_below(&self.paths, project, path).or_else(|| self.symlinks.first_below(project, path))
    }

    fn reference_type(&self, name: &str) -> Option<&ReferencePattern> {
        self.reference_types
            .iter()
            .map(|scoped| &scoped.pattern)
            .find(|pattern| pattern.name == name)
    }

    /// Extract occurrences with the configured reference types that apply to the
    /// document at `from`.
    #[must_use]
    pub fn extract(&self, document: &Document<'_>, from: &ArtifactRef) -> Vec<Reference> {
        let patterns = self
            .reference_types
            .iter()
            .filter(|scoped| scoped.applies_to(from));
        extract_references(document, patterns.map(|scoped| &scoped.pattern))
    }

    /// Keep the full match for workers even when only the id names the target.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn visit_configured(
        &self,
        document: &Document<'_>,
        from: &ArtifactRef,
        mut visit: impl FnMut(&str, Range<usize>, Range<usize>, ReferenceKind) -> Result<(), String>,
    ) -> Result<Vec<String>, String> {
        let mut errors = Vec::new();
        let patterns: Vec<_> = self
            .reference_types
            .iter()
            .filter(|p| p.applies_to(from))
            .map(|scoped| &scoped.pattern)
            .collect();
        let mut scan = |doc: &Document<'_>, mappings: Option<&crate::artifacts::text::Mappings>| {
            for (id, node) in doc.nodes().iter().enumerate() {
                for pattern in &patterns {
                    let mut result = Ok(());
                    pattern.extract_node(doc, id, node, &mut |reference, span, id_span| {
                        if result.is_err() {
                            return;
                        }
                        let original = |range| match mappings {
                            None => Ok(range),
                            Some(map) => original_span(map, range),
                        };
                        match (original(span), original(id_span)) {
                            (Ok(span), Ok(id_span)) => {
                                result = visit(&pattern.name, span, id_span, reference.kind);
                            }
                            (Err(error), _) | (_, Err(error)) => errors.push(error),
                        }
                    });
                    result?;
                }
            }
            Ok::<_, String>(())
        };
        scan(document, None)?;
        if document.syntax() == Syntax::Mdx {
            for (body, map) in mdx::comment_bodies(document) {
                scan(&Document::parse(&body), Some(&map))?;
            }
        }
        Ok(errors)
    }

    fn locate_link(
        &self,
        scope: &Scope,
        from: &ArtifactRef,
        path: &str,
        lookups: Lookups<'_>,
    ) -> Resolution {
        let decoded = match decode(path) {
            Ok(path) => path,
            Err(error) => return Resolution::Unavailable(error),
        };
        if let Some(page) = scope.page_candidates(&decoded) {
            self.locate_page(&scope.name, &page, path, lookups)
        } else if decoded.is_empty() {
            self.locate(&scope.name, &from.path, lookups)
        } else {
            self.locate(&scope.name, &from_document(&decoded, from), lookups)
        }
    }

    fn locate_page(
        &self,
        project: &str,
        candidates: &[String],
        route: &str,
        lookups: Lookups<'_>,
    ) -> Resolution {
        // Watch every candidate even if the first lookup fails.
        let results: Vec<_> = candidates
            .iter()
            .map(|path| self.locate(project, path, lookups))
            .collect();
        let mut targets = Vec::new();
        for result in results {
            match result {
                Resolution::Resolved(target) => targets.push(target),
                Resolution::Directory { .. } | Resolution::Missing(_) => {}
                other => return other,
            }
        }
        targets.sort();
        targets.dedup();
        match targets.len() {
            0 => Resolution::Missing(format!("{project}:{route}")),
            1 => Resolution::Resolved(targets.remove(0)),
            _ => Resolution::Ambiguous(targets),
        }
    }

    /// Find the file or directory at a path from the project root.
    fn locate(&self, project: &str, path: &str, lookups: Lookups<'_>) -> Resolution {
        let Some(path) = normalize(path) else {
            return Resolution::Missing("path escapes the project root".into());
        };
        if let Some(paths) = lookups
            && !path.is_empty()
        {
            paths.borrow_mut().insert(path.clone());
        }
        self.fragments.looked_up(project, &path);
        let followed = match self.symlinks.follow(project, &path) {
            Ok(followed) => followed,
            Err(reason) => return Resolution::Unavailable(reason),
        };
        let key = (project.to_owned(), followed);
        if let Some(target) = self.paths.get(&key) {
            Resolution::Resolved(target.clone())
        } else if let Some(entry) = self.first_below(&key.0, &key.1) {
            // Without any entry, the directory would be absent.
            if let Some(paths) = lookups {
                paths.borrow_mut().insert(entry.to_owned());
            }
            self.fragments.looked_up(project, entry);
            let (project, path) = key;
            Resolution::Directory { project, path }
        } else {
            Resolution::Missing(format!("{project}:{path}"))
        }
    }
}

/// An index that also holds the content of the document being checked. Use one
/// for all of the document's references, because it keeps what it learns.
pub struct DocumentResolver<'a> {
    index: &'a ReferenceIndex,
    current: Current<'a>,
}

type Lookups<'a> = Option<&'a std::cell::RefCell<BTreeSet<String>>>;

impl DocumentResolver<'_> {
    pub(crate) fn resolve_recording(
        &self,
        reference: &ReferenceKind,
        from: &ArtifactRef,
        lookups: Lookups<'_>,
    ) -> Resolution {
        self.index
            .resolve_with(reference, from, Some(&self.current), lookups)
    }
}

impl ReferenceResolver for DocumentResolver<'_> {
    fn resolve(&self, reference: &ReferenceKind, from: &ArtifactRef) -> Resolution {
        self.resolve_recording(reference, from, None)
    }
}

impl ReferenceResolver for ReferenceIndex {
    fn resolve(&self, reference: &ReferenceKind, from: &ArtifactRef) -> Resolution {
        self.resolve_with(reference, from, None, None)
    }
}

impl ReferenceIndex {
    fn resolve_with(
        &self,
        reference: &ReferenceKind,
        from: &ArtifactRef,
        document: Option<&Current<'_>>,
        lookups: Lookups<'_>,
    ) -> Resolution {
        let project = match reference {
            ReferenceKind::Symbol {
                project: Some(project),
                ..
            }
            | ReferenceKind::Path {
                project: Some(project),
                ..
            } => project,
            _ => &from.project,
        };
        let Some(scope) = self.scopes.get(project).filter(|scope| scope.complete) else {
            return Resolution::Unavailable(format!("project {project:?} is absent or incomplete"));
        };
        match reference {
            ReferenceKind::File(destination) => {
                let (path, fragment) = destination
                    .split_once('#')
                    .map_or((destination.as_str(), None), |(p, f)| (p, Some(f)));
                let (path, query) = path.split_once('?').unwrap_or((path, ""));
                let found = self.locate_link(scope, from, path, lookups);
                let Some(fragment) = fragment.filter(|fragment| !fragment.is_empty()) else {
                    return found;
                };
                match found {
                    Resolution::Resolved(target) => {
                        let current = document.filter(|document| *document.from == target);
                        self.fragment(scope, &target, query, fragment, current)
                    }
                    Resolution::Directory { project, path } => Resolution::Unavailable(format!(
                        "{project}:{path} is a directory, so its fragment can't be checked"
                    )),
                    found => found,
                }
            }
            ReferenceKind::Path { path, base, .. } => {
                // A backslash might be a Windows separator or part of a name.
                if path.contains('\\') {
                    return Resolution::Unavailable(format!(
                        "path {path:?} contains a backslash, which is not supported"
                    ));
                }
                match base {
                    PathBase::Document => self.locate(project, &from_document(path, from), None),
                    PathBase::Project => self.locate(project, path, None),
                }
            }
            ReferenceKind::Symbol {
                reference_type, id, ..
            } => {
                match self.reference_type(reference_type) {
                    None => {
                        return Resolution::Unavailable(format!(
                            "unknown reference type {reference_type:?}"
                        ));
                    }
                    Some(pattern) if pattern.paths_from.is_some() => {
                        return Resolution::Unavailable(format!(
                            "reference type {reference_type:?} names file paths, not identifiers"
                        ));
                    }
                    Some(_) => {}
                }
                let key = (project.clone(), reference_type.clone(), id.clone());
                if let Some(reason) = self
                    .unfollowed
                    .get(&key)
                    .or_else(|| self.unexpanded.get(project))
                {
                    return Resolution::Unavailable(reason.clone());
                }
                let targets = self.symbols.get(&key).into_iter().flatten();
                for target in targets.clone() {
                    self.fragments.looked_up(&target.project, &target.path);
                }
                let mut targets = targets.cloned();
                match (targets.next(), targets.next()) {
                    (None, _) => self.symlinks.unseen(project).map_or_else(
                        || Resolution::Missing(format!("{project}:{reference_type}:{id}")),
                        |reason| {
                            Resolution::Unavailable(format!(
                                "{reference_type} {id} has no definition in the inventory, but {reason}"
                            ))
                        },
                    ),
                    (Some(target), None) => Resolution::Resolved(target),
                    (Some(first), Some(second)) => {
                        Resolution::Ambiguous([first, second].into_iter().chain(targets).collect())
                    }
                }
            }
        }
    }
}

impl ReferenceIndex {
    /// Resolve decimal digits to the files whose identifiers differ from them only
    /// in leading zeros. Several such identifiers are ambiguous, even if one is
    /// spelled exactly like `digits`.
    pub(crate) fn resolve_number(
        &self,
        reference_type: &str,
        digits: &str,
        from: &ArtifactRef,
    ) -> Resolution {
        let resolve = |id: &str| {
            let kind = ReferenceKind::Symbol {
                reference_type: reference_type.to_owned(),
                id: id.to_owned(),
                project: None,
            };
            self.resolve(&kind, from)
        };
        let ids: BTreeSet<_> = self
            .symbols
            .keys()
            .chain(self.unfollowed.keys())
            .filter(|(project, name, id)| {
                *project == from.project && name == reference_type && same_number(id, digits)
            })
            .map(|(_, _, id)| id)
            .collect();
        let mut targets = BTreeSet::new();
        for id in ids {
            match resolve(id) {
                Resolution::Resolved(target) => {
                    targets.insert(target);
                }
                Resolution::Ambiguous(several) => targets.extend(several),
                // An identifier that can't be resolved could name another file.
                unresolved => return unresolved,
            }
        }
        if targets.len() > 1 {
            return Resolution::Ambiguous(targets.into_iter().collect());
        }
        targets
            .pop_first()
            .map_or_else(|| resolve(digits), Resolution::Resolved)
    }
}

/// Whether both are decimal digits that differ only in leading zeros.
fn same_number(a: &str, b: &str) -> bool {
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    digits(a) && digits(b) && a.trim_start_matches('0') == b.trim_start_matches('0')
}

/// A path in the document at `from`, as a path from the project root.
fn from_document(path: &str, from: &ArtifactRef) -> String {
    match from.path.rsplit_once('/') {
        Some((parent, _)) if !path.starts_with('/') => format!("{parent}/{path}"),
        _ => path.to_owned(),
    }
}

impl ReferenceIndex {
    fn fragment(
        &self,
        scope: &Scope,
        target: &ArtifactRef,
        query: &str,
        fragment: &str,
        current: Option<&Current<'_>>,
    ) -> Resolution {
        let found = decode(fragment)
            .map_err(|error| format!("fragment {fragment:?}: {error}"))
            .and_then(|fragment| {
                self.fragments
                    .find(scope, target, query, &fragment, current)
            });
        match found {
            Ok(Match::Found) => Resolution::Resolved(target.clone()),
            Ok(Match::Missing(reason)) => Resolution::MissingFragment(reason),
            Err(reason) => Resolution::Unavailable(reason),
        }
    }
}

/// The identifier that a definition pattern captures from `path`.
///
/// # Errors
/// Returns an error if a matching path has no usable identifier.
pub fn defined(definitions: &Regex, path: &str) -> Result<Option<String>, String> {
    let Some(captures) = definitions.captures(path) else {
        return Ok(None);
    };
    captures
        .name("id")
        .filter(|id| !id.is_empty())
        .map(|id| Some(id.as_str().to_owned()))
        .ok_or_else(|| "definition matched without a nonempty id".into())
}

/// The path of the first entry below `directory` in a map by project and path.
fn first_below<'a, T>(
    entries: &'a BTreeMap<(String, String), T>,
    project: &str,
    directory: &str,
) -> Option<&'a str> {
    let start = (project.to_owned(), symlinks::below(directory));
    entries
        .range(&start..)
        .next()
        .filter(|((other, path), _)| other == project && path.starts_with(&start.1))
        .map(|((_, path), _)| path.as_str())
}

/// Whether `path` names something below the project root, in normal form.
fn canonical(path: &str) -> bool {
    !path.is_empty() && !path.starts_with('/') && normalize(path).as_deref() == Some(path)
}

/// Compile an identifier pattern for a reference or a definition.
///
/// # Errors
/// Rejects invalid expressions and expressions without a named id capture.
pub fn capture_regex(pattern: &str) -> Result<Regex, String> {
    let regex = Regex::new(pattern).map_err(|error| error.to_string())?;
    if !regex.capture_names().any(|name| name == Some("id")) {
        return Err("reference and definition patterns require a named id capture".into());
    }
    Ok(regex)
}

fn normalize(path: &str) -> Option<String> {
    if path.contains('\\') {
        return None;
    }
    let mut parts = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            _ => parts.push(part),
        }
    }
    Some(parts.join("/"))
}

/// Return the local destination of a Markdown link or image.
#[must_use]
pub fn local_destination<'a>(link: &'a crate::artifacts::markdown::Link<'_>) -> Option<&'a str> {
    // Email autolinks omit the mailto scheme in the parsed destination.
    (link.kind != LinkKind::Email && !external(&link.destination)).then_some(&link.destination)
}

fn external(destination: &str) -> bool {
    destination.starts_with("//")
        || destination.split_once(':').is_some_and(|(scheme, _)| {
            scheme.starts_with(|c: char| c.is_ascii_alphabetic())
                && scheme
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
        })
}

fn decode(path: &str) -> Result<String, String> {
    let bytes = path.as_bytes();
    let mut decoded = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let pair = bytes.get(i + 1..i + 3).ok_or("invalid percent escape")?;
            let pair = std::str::from_utf8(pair).map_err(|_| "invalid percent escape")?;
            decoded.push(u8::from_str_radix(pair, 16).map_err(|_| "invalid percent escape")?);
            i += 3;
        } else {
            decoded.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(decoded).map_err(|_| "percent escapes are not UTF-8".into())
}

/// The source range of each line of a code block's content, without its line
/// ending, indentation that Markdown removes, or quote markers.
fn code_lines(document: &Document<'_>, block: NodeId) -> Vec<Range<usize>> {
    let mut lines: Vec<Range<usize>> = Vec::new();
    for text in document.children(block) {
        let span = text.span();
        let mut start = span.start;
        for line in document.source()[span].split_inclusive(['\r', '\n']) {
            let end = start + line.trim_end_matches(['\r', '\n']).len();
            match lines.last_mut() {
                // The parser can split one line.
                Some(last) if last.end == start => last.end = end,
                _ => lines.push(start..end),
            }
            start += line.len();
        }
    }
    lines
}

/// Extract local Markdown links/images and the literal references that
/// `patterns` match.
/// A comment in an MDX document's JavaScript is read as Markdown, like a comment in
/// a source file. Raw HTML is excluded. Symbols use original source spelling.
/// URL fragments and queries are retained for resolution. Remote URL schemes and email autolinks are
/// outside this check.
#[must_use]
pub fn extract_references<'a>(
    document: &Document<'_>,
    patterns: impl IntoIterator<Item = &'a ReferencePattern>,
) -> Vec<Reference> {
    let patterns: Vec<_> = patterns.into_iter().collect();
    let mut result = Vec::new();
    for (id, node) in document.nodes().iter().enumerate() {
        match node.kind() {
            NodeKind::Link(link) | NodeKind::Image(link) => {
                if let Some(destination) = local_destination(link) {
                    result.push(Reference {
                        kind: ReferenceKind::File(destination.into()),
                        span: node.span(),
                        image: matches!(node.kind(), NodeKind::Image(_)),
                        in_comment: false,
                    });
                }
            }
            _ => {
                for pattern in &patterns {
                    pattern.extract_node(document, id, node, &mut |reference, _, _| {
                        result.push(reference);
                    });
                }
            }
        }
    }
    if document.syntax() == Syntax::Mdx {
        for (body, mappings) in mdx::comment_bodies(document) {
            let found = extract_references(&Document::parse(&body), patterns.iter().copied());
            result.extend(found.into_iter().filter_map(|reference| {
                // A reference has text, so it always has a range in the comment.
                Some(Reference {
                    span: original_span(&mappings, reference.span).ok()?,
                    in_comment: true,
                    ..reference
                })
            }));
        }
    }
    result.sort_by_key(|reference| (reference.span.start, reference.span.end));
    result
}
