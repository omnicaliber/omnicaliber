//! Compare names in independently selected sections and object declarations.
use std::{collections::HashSet, ops::Range, sync::Arc};

use omnicaliber_core::{
    artifacts::{
        headings::{HeadingArtifact, HeadingLocation},
        markdown::Document,
    },
    execution::{
        Finding, RelatedLocation,
        linked_source::{
            Linked, LinkedFile, LinkedFiles, LiteralKind, SourceFile, has_source_facts,
        },
        rule_executor::PreparedLinkedSource,
    },
    finding_management::suppressions::Suppressions,
    formats::Format,
    rule_definition::{Metadata, RuleDefinition, SourceRequirements},
    rules::CheckResult,
};
use regex::Regex;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

const ID: &str = "omnicaliber/name-sets";

#[derive(Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Options {
    comparisons: Vec<Comparison>,
}

#[derive(Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Comparison {
    left: Side,
    right: Side,
    relation: Relation,
}

#[derive(Clone, Copy, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
enum Relation {
    Equal,
    Subset,
    Superset,
}

#[derive(Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Side {
    /// Slash-separated path from the checkout root.
    file: String,
    select: Selector,
    /// Permit these names to occur only on this side.
    #[serde(default)]
    allow_extra: Vec<Exception>,
}

#[derive(Clone, Deserialize, Serialize, JsonSchema)]
#[serde(untagged, deny_unknown_fields)]
enum Exception {
    Name(String),
    Explained { name: String, reason: String },
}

impl Exception {
    fn into_name(self) -> Result<String, String> {
        match self {
            Self::Explained { name, reason } if reason.trim().is_empty() => {
                Err(format!("allow_extra needs a nonblank reason for {name:?}"))
            }
            Self::Name(name) | Self::Explained { name, .. } => Ok(name),
        }
    }
}

#[derive(Clone, Deserialize, Serialize, JsonSchema)]
#[serde(untagged, deny_unknown_fields)]
enum Selector {
    Capture {
        pattern: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        section: Option<String>,
    },
    Keys {
        keys: String,
    },
}

struct Scope {
    file: String,
    allowed: HashSet<String>,
    select: Extractor,
    label: String,
}

enum Extractor {
    Capture(Regex, Option<String>),
    Keys(String),
}

impl Side {
    fn compile(self) -> Result<Scope, String> {
        let path = &self.file;
        if path.contains(['\\', ':'])
            || path.split('/').any(|s| matches!(s, "" | "." | ".."))
            || !has_source_facts(path)
        {
            return Err(format!(
                "expected a supported checkout-relative file, got {path:?}"
            ));
        }
        let (select, label) = match &self.select {
            Selector::Keys { keys } => {
                if keys.trim().is_empty() {
                    return Err("expected a declaration name".into());
                }
                (
                    Extractor::Keys(keys.clone()),
                    format!("{path} declaration {keys:?}"),
                )
            }
            Selector::Capture { pattern, section } => {
                let regex = Regex::new(pattern).map_err(|e| e.to_string())?;
                if regex.captures_len() != 2 {
                    return Err("pattern must have exactly one capture group".into());
                }
                let label = if let Some(title) = section {
                    if title.trim().is_empty() || Format::from_path(path) != Some(Format::Markdown)
                    {
                        return Err("section requires a heading and a Markdown file".into());
                    }
                    format!("{path} section {title:?} matching {pattern:?}")
                } else {
                    format!("{path} matching {pattern:?}")
                };
                (Extractor::Capture(regex, section.clone()), label)
            }
        };
        Ok(Scope {
            file: self.file,
            allowed: self
                .allow_extra
                .into_iter()
                .map(Exception::into_name)
                .collect::<Result<_, _>>()?,
            select,
            label,
        })
    }
}

/// Checkout paths in configuration order for the name-sets audit.
///
/// # Errors
/// Rejects malformed comparisons and invalid checkout paths.
pub fn comparison_paths(options: &serde_json::Value) -> Result<Vec<[String; 2]>, String> {
    let mut options: Options =
        serde_json::from_value(options.clone()).map_err(|e| e.to_string())?;
    Definition::validate(&mut options)?;
    Ok(options
        .comparisons
        .into_iter()
        .map(|pair| [pair.left.file, pair.right.file])
        .collect())
}

pub(crate) struct Definition;
omnicaliber_core::rule_definition!(Definition);
impl RuleDefinition for Definition {
    const SOURCE_REQUIREMENTS: SourceRequirements = SourceRequirements::SourceAndDeclarations;
    const GUIDANCE: Option<&'static str> = Some(
        "Check the selected names in both files. Add missing names or remove obsolete entries.",
    );
    type Options = Options;
    type Prepared = PreparedLinkedSource;
    fn metadata() -> Metadata {
        Metadata {
            id: omnicaliber_core::rule_id::RuleId::from_static(ID),
            docs: omnicaliber_core::rules::catalog::RuleDoc {
                summary: "A name in one file is missing from the selected section or declaration in another.",
                rationale: "A registry and its documentation can drift even when they list names in different orders.",
                fix: "Update either list or allow a deliberate extra on the side where it occurs.",
                limitations: &[
                    "Check either checkout-relative file to compare both sets. Findings cite the file where the name occurs. The linked file limits of `omnicaliber/sync` apply.",
                    "Use `equal`, `subset` or `superset` from left to right. Names match exactly. On each side, `allow_extra` accepts exact names or objects with `name` and `reason`.",
                    "Select one regex capture in raw text, optionally under a unique Markdown heading, or static top-level keys of a named JavaScript, TypeScript or TSX object or Python dictionary. Later writes through a simple alias can make the registry ambiguous. Unresolved keys prevent claims of absence on that side.",
                ],
            },
            analysis: omnicaliber_core::rules::catalog::Analysis::LinkedSource,
            services: omnicaliber_core::rule_services::RuleServices::NONE,
            fix_safety: None,
            severity: omnicaliber_core::severity::Severity::Error,
            locality: omnicaliber_core::rules::Locality::Project,
            confidence_threshold: None,
            supports_confidence_threshold: false,
            available_in_browser: true,
            supports_comment_bodies: false,
            on_by_default: false,
            semantics: "2".into(),
        }
    }

    fn validate(options: &mut Options) -> Result<(), String> {
        if options.comparisons.is_empty() {
            return Err("expected at least one comparison".into());
        }
        for pair in &options.comparisons {
            pair.left.clone().compile()?;
            pair.right.clone().compile()?;
        }
        Ok(())
    }
    fn prepare(options: Options) -> Result<Self::Prepared, String> {
        let mut pairs = Vec::new();
        for pair in options.comparisons {
            pairs.push(PreparedPair {
                options: serde_json::to_value(&pair).map_err(|error| error.to_string())?,
                left: pair.left.compile()?,
                right: pair.right.compile()?,
                relation: pair.relation,
            });
        }
        Ok(PreparedLinkedSource(Arc::new(
            move |file, files, suppressions| {
                let mut report = CheckResult::default();
                for pair in &pairs {
                    compare(file, files, pair, suppressions, &mut report);
                }
                report
            },
        )))
    }
}

#[derive(Default)]
struct Evidence {
    anchor: Range<usize>,
    names: Vec<(String, Range<usize>)>,
    problems: Vec<String>,
}

fn section_body(
    source: &str,
    title: &str,
    anchor: &mut Range<usize>,
) -> Result<Range<usize>, String> {
    let doc = Document::parse_with_front_matter(source).map_err(|e| e.to_string())?;
    let facts = doc.heading_facts().map_err(|e| e.to_string())?;
    let mut body: Option<Range<usize>> = None;
    let mut level = None;
    for heading in facts.headings().iter().filter(|h| h.top_level) {
        let HeadingLocation::Text(span) = &heading.location else {
            return Err("missing heading location".into());
        };
        if let Some(range) = &mut body
            && level.is_some_and(|rank| heading.level <= rank)
        {
            range.end = span.start;
            level = None;
        }
        if heading.text == title {
            if body.is_some() {
                return Err("ambiguous heading".into());
            }
            anchor.clone_from(span);
            body = Some(span.end..source.len());
            level = Some(heading.level);
        }
    }
    body.ok_or_else(|| "missing heading".into())
}

impl Scope {
    fn read(&self, files: &dyn LinkedFiles) -> Result<Arc<LinkedFile>, String> {
        match files.read(&self.file) {
            Linked::Found(link) => Ok(link),
            Linked::Missing => Err("file does not exist".to_owned()),
            Linked::OutsideRoot => Err("file resolves outside the checkout".to_owned()),
            Linked::Unsupported(ext) => Err(format!("unsupported extension {ext}")),
            Linked::Unreadable(reason) => Err(reason),
            Linked::LimitReached => Err("linked file limit reached".to_owned()),
        }
    }

    fn extract(&self, file: &SourceFile<'_>) -> Result<Evidence, String> {
        let mut result = Evidence::default();
        match &self.select {
            Extractor::Capture(regex, title) => {
                let span = match title {
                    Some(title) => section_body(file.source, title, &mut result.anchor)?,
                    None => 0..file.source.len(),
                };
                for captures in regex.captures_iter(&file.source[span.clone()]) {
                    if let Some(name) = captures.get(1).filter(|m| !m.is_empty()) {
                        result.names.push((
                            name.as_str().to_owned(),
                            span.start + name.start()..span.start + name.end(),
                        ));
                    } else if result.problems.is_empty() {
                        result.problems.push("missing or empty capture".into());
                    }
                }
            }
            Extractor::Keys(keys) => {
                let facts = file
                    .facts
                    .declarations
                    .as_ref()
                    .ok_or("no declarations provider")?;
                result.problems.clone_from(&facts.errors);
                let mut matches = facts.declarations.iter().filter(|d| d.name == *keys);
                let declaration = matches.next().ok_or("missing declaration")?;
                if matches.next().is_some() {
                    return Err("ambiguous declaration".into());
                }
                if !matches!(
                    declaration.parts.first().map(|p| &p.kind),
                    Some(LiteralKind::Object)
                ) {
                    return Err("expected an object literal".into());
                }
                result.anchor.clone_from(&declaration.name_span);
                let mut dynamic = false;
                for part in declaration.parts.iter().filter(|p| p.parent == Some(0)) {
                    if let (Some(name), Some(span)) = (&part.key, &part.key_span) {
                        result.names.push((name.clone(), span.clone()));
                    } else {
                        dynamic = true;
                    }
                }
                if dynamic {
                    result.problems.push("unresolved object keys".into());
                }
            }
        }
        Ok(result)
    }

    fn collect(&self, file: &SourceFile<'_>, report: &mut CheckResult) -> Evidence {
        let evidence = self.extract(file).unwrap_or_else(|problem| Evidence {
            problems: vec![problem],
            ..Evidence::default()
        });
        for problem in &evidence.problems {
            report
                .errors
                .push(format!("{}: {problem}", self.label).into());
        }
        evidence
    }
}

struct PreparedPair {
    left: Scope,
    right: Scope,
    relation: Relation,
    options: serde_json::Value,
}

fn compare(
    file: &SourceFile<'_>,
    files: &dyn LinkedFiles,
    pair: &PreparedPair,
    suppressions: &Suppressions,
    report: &mut CheckResult,
) {
    let PreparedPair {
        left,
        right,
        relation,
        options,
    } = pair;
    let needs_right = !matches!(relation, Relation::Superset);
    let needs_left = !matches!(relation, Relation::Subset);
    let (local, other, forward, reverse) = if file.path == left.file {
        (left, right, needs_right, needs_left)
    } else if file.path == right.file {
        (right, left, needs_left, needs_right)
    } else {
        return;
    };
    let observed = local.collect(file, report);
    let peer = if file.path == other.file {
        None
    } else {
        let link = match other.read(files) {
            Ok(link) => link,
            Err(reason) => {
                report
                    .errors
                    .push(format!("{}: {reason}", other.label).into());
                return;
            }
        };
        Some(link)
    };
    let linked = peer.as_ref().map(|link| SourceFile {
        path: &link.path,
        source: &link.text,
        facts: &link.facts,
    });
    let opposite = other.collect(linked.as_ref().unwrap_or(file), report);
    let mut emit = |finding: Finding| {
        if !suppressions.suppressed(file.source, ID, finding.span.start) {
            report.findings.push(finding);
        }
    };
    if forward {
        let related = peer.as_ref().map_or_else(
            || RelatedLocation::SameArtifact(opposite.anchor.clone()),
            |link| link.cited(opposite.anchor.clone()),
        );
        differences(local, &observed, other, &opposite, &related, &mut emit);
    }
    if !reverse {
        return;
    }
    let anchor = RelatedLocation::SameArtifact(observed.anchor.clone());
    let Some(link) = peer else {
        differences(other, &opposite, local, &observed, &anchor, emit);
        return;
    };
    if files.checks_separately(&other.file, ID, &|settings| {
        settings["comparisons"]
            .as_array()
            .is_some_and(|pairs| pairs.contains(options))
    }) {
        return;
    }
    let directives = match link.suppressions(suppressions) {
        Ok(directives) => directives,
        Err(reason) => {
            report
                .errors
                .push(format!("{}: {reason}", link.path).into());
            return;
        }
    };
    let starts = omnicaliber_core::artifacts::text::line_starts(&link.text);
    differences(
        other,
        &opposite,
        local,
        &observed,
        &anchor,
        |mut finding| {
            let offset = finding.span.start;
            if directives.suppressed(link.text.as_ref(), ID, offset) {
                return;
            }
            let row = starts.partition_point(|start| *start <= offset);
            let column = offset - starts[row - 1] + 1;
            finding.message = format!(
                "{} (found at {}:{row}:{column})",
                finding.message, link.path
            );
            finding.related = vec![link.cited(finding.span)];
            finding.span = observed.anchor.clone();
            report.findings.push(finding);
        },
    );
}

fn differences(
    local: &Scope,
    observed: &Evidence,
    other: &Scope,
    opposite: &Evidence,
    related: &RelatedLocation,
    mut emit: impl FnMut(Finding),
) {
    // Only the side where we claim absence needs complete coverage.
    if !opposite.problems.is_empty() {
        return;
    }
    let known: HashSet<_> = opposite.names.iter().map(|(name, _)| name).collect();
    for (name, span) in &observed.names {
        if known.contains(name) || local.allowed.contains(name) {
            continue;
        }
        emit(Finding {
            rule_id: omnicaliber_core::rule_id::RuleId::from_static(ID),
            finding_code: Some("missing-name".into()),
            reference_type: None,
            structured: None,
            message: format!("{name:?} is missing from {}", other.label),
            span: span.clone(),
            related: vec![related.clone()],
            frequency: None,
            confidence: None,
            fix: None,
        });
    }
}
