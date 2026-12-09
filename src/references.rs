//! Resolve file and symbolic references against an explicit, immutable inventory.
use crate::rules::CheckResult;
use std::{collections::BTreeMap, ops::Range};

use regex::Regex;
use serde::Deserialize;

pub use crate::artifacts::evidence::Target;
use crate::rules::references::check_references;
use crate::{Document, NodeKind};

/// A configured reference type for symbolic references and their definitions.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReferenceType {
    /// Rule-defined namespace for identifiers.
    pub name: String,
    /// Regex with a named `id` capture and optional `project` capture.
    pub references: String,
    /// Regex over project-relative paths with a named `id` capture.
    pub definitions: String,
    /// Whether to recognize references in inline code. Blocks are always excluded.
    #[serde(default = "yes")]
    pub inline_code: bool,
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
}

/// Portable inventory. Loading it performs no network or filesystem access.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Inventory {
    /// Projects whose targets this inventory describes.
    pub projects: Vec<Scope>,
    /// Targets with revisions; duplicate paths are invalid.
    pub targets: Vec<Target>,
    /// Rule-defined reference types with path-based definition strategies.
    pub reference_types: Vec<ReferenceType>,
}

/// A reference's interpretation, independent of its spelling and location.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReferenceKind {
    /// File path relative to the referring file, or project-root relative with `/`.
    File(String),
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
    /// Source envelope; for Markdown links this includes the full link syntax.
    pub span: Range<usize>,
}

/// Resolution distinguishes invalid references from incomplete execution.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Resolution {
    /// Exactly one target exists in a complete scope.
    Resolved(Target),
    /// No target exists in a complete scope.
    Missing(String),
    /// Multiple definitions claim the same identifier.
    Ambiguous(Vec<Target>),
    /// The required scope or resolution capability is unavailable.
    Unavailable(String),
}

/// Extension point for applications with their own reference storage or strategies.
pub trait ReferenceResolver {
    /// Resolve using the referring artifact's namespace and relative path.
    fn resolve(&self, reference: &ReferenceKind, from: &Target) -> Resolution;
}

/// A rule-defined reference pattern, independent of target storage or resolution.
/// Feed its extracted occurrences to any `ReferenceResolver`.
pub struct ReferencePattern {
    name: String,
    references: Regex,
    inline_code: bool,
}

impl ReferencePattern {
    /// Compile a named pattern with an `id` capture and optional `project` capture.
    ///
    /// # Errors
    /// Rejects an empty type name, invalid regex, or missing named `id` capture.
    pub fn new(name: &str, pattern: &str, inline_code: bool) -> Result<Self, String> {
        if name.is_empty() {
            return Err("reference type names must be nonempty".into());
        }
        Ok(Self {
            name: name.into(),
            references: capture_regex(pattern)?,
            inline_code,
        })
    }

    /// Extract this reference type with source spans, without requiring an inventory.
    #[must_use]
    pub fn extract(&self, document: &Document<'_>) -> Vec<Reference> {
        let mut result = Vec::new();
        for node in document.nodes() {
            self.extract_node(document, node, &mut result);
        }
        result
    }

    fn extract_node(
        &self,
        document: &Document<'_>,
        node: &crate::Node<'_>,
        result: &mut Vec<Reference>,
    ) {
        if !matches!(node.kind(), NodeKind::Text(_) | NodeKind::Code(_))
            || (matches!(node.kind(), NodeKind::Code(_)) && !self.inline_code)
        {
            return;
        }
        let mut parent = node.parent();
        while let Some(id) = parent {
            let ancestor = &document.nodes()[id];
            if matches!(
                ancestor.kind(),
                NodeKind::CodeBlock(_) | NodeKind::HtmlBlock
            ) {
                return;
            }
            parent = ancestor.parent();
        }
        let span = node.span();
        let source = &document.source()[span.clone()];
        for captures in self.references.captures_iter(source) {
            if let (Some(whole), Some(id)) = (captures.get(0), captures.name("id")) {
                if id.is_empty() {
                    continue;
                }
                result.push(Reference {
                    kind: ReferenceKind::Symbol {
                        reference_type: self.name.clone(),
                        id: id.as_str().into(),
                        project: captures.name("project").map(|m| m.as_str().into()),
                    },
                    span: span.start + whole.start()..span.start + whole.end(),
                });
            }
        }
    }
}

/// Reusable index built once for a declared inventory snapshot.
pub struct ReferenceIndex {
    scopes: BTreeMap<String, bool>,
    paths: BTreeMap<(String, String), Target>,
    symbols: BTreeMap<(String, String, String), Vec<Target>>,
    reference_types: Vec<ReferencePattern>,
}

impl ReferenceIndex {
    /// Validate and index all targets, including targets that will not be linted.
    ///
    /// # Errors
    /// Rejects invalid regexes/captures, duplicate project, reference type, and path identities,
    /// undeclared projects, empty revisions, and noncanonical paths.
    pub fn new(inventory: Inventory) -> Result<Self, String> {
        let mut index = Self {
            scopes: BTreeMap::new(),
            paths: BTreeMap::new(),
            symbols: BTreeMap::new(),
            reference_types: Vec::new(),
        };
        for scope in inventory.projects {
            if scope.name.is_empty() || index.scopes.insert(scope.name, scope.complete).is_some() {
                return Err("project namespaces must be nonempty and unique".into());
            }
        }
        for target in inventory.targets {
            if !index.scopes.contains_key(&target.project) || target.revision.is_empty() {
                return Err("targets require a declared project and nonempty revision".into());
            }
            if target.path.is_empty()
                || target.path.starts_with('/')
                || normalize(&target.path).as_deref() != Some(target.path.as_str())
            {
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
        for config in inventory.reference_types {
            if config.name.is_empty() || index.reference_types.iter().any(|c| c.name == config.name)
            {
                return Err("reference type names must be nonempty and unique".into());
            }
            let pattern =
                ReferencePattern::new(&config.name, &config.references, config.inline_code)?;
            let definitions = capture_regex(&config.definitions)?;
            for target in index.paths.values() {
                if let Some(captures) = definitions.captures(&target.path) {
                    let id = captures
                        .name("id")
                        .filter(|m| !m.is_empty())
                        .ok_or("definition matched without a nonempty id")?;
                    index
                        .symbols
                        .entry((
                            target.project.clone(),
                            config.name.clone(),
                            id.as_str().into(),
                        ))
                        .or_default()
                        .push(target.clone());
                }
            }
            index.reference_types.push(pattern);
        }
        Ok(index)
    }

    /// Extract occurrences with the configured Markdown reference patterns.
    #[must_use]
    pub fn extract(&self, document: &Document<'_>) -> Vec<Reference> {
        extract_references(document, &self.reference_types)
    }

    /// Check extracted occurrences with this index, preserving failures separately.
    #[must_use]
    pub fn check(&self, document: &Document<'_>, from: &Target) -> CheckResult {
        check_references(
            "omnicaliber/references-exist",
            document,
            from,
            &self.extract(document),
            self,
        )
    }
}

impl ReferenceResolver for ReferenceIndex {
    fn resolve(&self, reference: &ReferenceKind, from: &Target) -> Resolution {
        let project = match reference {
            ReferenceKind::Symbol {
                project: Some(project),
                ..
            } => project,
            _ => &from.project,
        };
        if self.scopes.get(project) != Some(&true) {
            return Resolution::Unavailable(format!("project {project:?} is absent or incomplete"));
        }
        match reference {
            ReferenceKind::File(destination) => {
                let (path, fragment) = destination
                    .split_once('#')
                    .map_or((destination.as_str(), None), |(p, f)| (p, Some(f)));
                let path = path.split_once('?').map_or(path, |(p, _)| p);
                let decoded = match decode_path(path) {
                    Ok(path) => path,
                    Err(error) => return Resolution::Unavailable(error),
                };
                let candidate = if decoded.is_empty() {
                    from.path.clone()
                } else if decoded.starts_with('/') {
                    decoded.trim_start_matches('/').into()
                } else {
                    format!(
                        "{}{decoded}",
                        from.path
                            .rsplit_once('/')
                            .map_or(String::new(), |(parent, _)| format!("{parent}/"))
                    )
                };
                let Some(path) = normalize(&candidate) else {
                    return Resolution::Missing("path escapes the project root".into());
                };
                match self.paths.get(&(project.clone(), path.clone())) {
                    None => Resolution::Missing(format!("{project}:{path}")),
                    Some(_) if fragment.is_some_and(|fragment| !fragment.is_empty()) => {
                        Resolution::Unavailable(
                            "fragment validation requires a fragment resolver".into(),
                        )
                    }
                    Some(target) => Resolution::Resolved(target.clone()),
                }
            }
            ReferenceKind::Symbol {
                reference_type, id, ..
            } => {
                if !self
                    .reference_types
                    .iter()
                    .any(|c| &c.name == reference_type)
                {
                    return Resolution::Unavailable(format!(
                        "unknown reference type {reference_type:?}"
                    ));
                }
                match self
                    .symbols
                    .get(&(project.clone(), reference_type.clone(), id.clone()))
                    .map(Vec::as_slice)
                {
                    None | Some([]) => {
                        Resolution::Missing(format!("{project}:{reference_type}:{id}"))
                    }
                    Some([target]) => Resolution::Resolved(target.clone()),
                    Some(targets) => Resolution::Ambiguous(targets.to_vec()),
                }
            }
        }
    }
}

fn capture_regex(pattern: &str) -> Result<Regex, String> {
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

fn external(destination: &str) -> bool {
    destination.starts_with("//")
        || destination.split_once(':').is_some_and(|(scheme, _)| {
            scheme.starts_with(|c: char| c.is_ascii_alphabetic())
                && scheme
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
        })
}

fn decode_path(path: &str) -> Result<String, String> {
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
    String::from_utf8(decoded).map_err(|_| "path is not UTF-8".into())
}

/// Extract local Markdown links/images and literal symbolic references.
/// Code blocks and raw HTML are excluded. Symbols use original source spelling.
/// URL fragments and queries are retained for resolution to reject unsupported
/// fragment validation explicitly. Remote URL schemes are outside this check.
#[must_use]
pub fn extract_references(
    document: &Document<'_>,
    patterns: &[ReferencePattern],
) -> Vec<Reference> {
    let mut result = Vec::new();
    for node in document.nodes() {
        match node.kind() {
            NodeKind::Link(link) | NodeKind::Image(link) => {
                let destination = link.destination.as_ref();
                if !external(destination) {
                    result.push(Reference {
                        kind: ReferenceKind::File(destination.into()),
                        span: node.span(),
                    });
                }
            }
            NodeKind::Text(_) | NodeKind::Code(_) => {
                for pattern in patterns {
                    pattern.extract_node(document, node, &mut result);
                }
            }
            _ => {}
        }
    }
    result.sort_by_key(|reference| (reference.span.start, reference.span.end));
    result
}
