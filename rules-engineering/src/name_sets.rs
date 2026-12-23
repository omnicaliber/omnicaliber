//! Compare names in independently selected sections and object declarations.
use std::{collections::HashSet, ops::Range, sync::Arc};

use omnicaliber_core::{
    artifacts::{
        headings::{HeadingArtifact, HeadingLocation},
        markdown::Document,
    },
    execution::{
        Finding, RelatedLocation,
        linked_source::{Linked, LinkedFiles, LiteralKind, SourceFile, has_source_facts},
        rule_executor::PreparedLinkedSource,
    },
    formats::Format,
    rule_definition::{Metadata, RuleDefinition},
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
    allow_extra: Vec<String>,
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
            allowed: self.allow_extra.into_iter().collect(),
            select,
            label,
        })
    }
}

pub(crate) struct Definition;
omnicaliber_core::rule_definition!(Definition);
impl RuleDefinition for Definition {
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
                    "Check both checkout-relative files to see both directions. Each checked file reports its own occurrences. The linked file limits of `omnicaliber/sync` apply.",
                    "Use `equal`, `subset` or `superset` from left to right. Names match exactly. Each side may allow extra names with `allow_extra`.",
                    "Select one regex capture in raw text, optionally under a unique Markdown heading, or static top-level keys of a named TypeScript object or Python dictionary. Unresolved keys prevent claims of absence on that side.",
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
            semantics: "1".into(),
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
            pairs.push((pair.left.compile()?, pair.right.compile()?, pair.relation));
        }
        Ok(PreparedLinkedSource(Arc::new(
            move |file, files, suppressions| {
                let mut report = CheckResult::default();
                for (left, right, relation) in &pairs {
                    compare(file, files, left, right, *relation, &mut report);
                }
                report
                    .findings
                    .retain(|f| !suppressions.suppressed(file.source, ID, f.span.start));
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

fn compare(
    file: &SourceFile<'_>,
    files: &dyn LinkedFiles,
    left: &Scope,
    right: &Scope,
    relation: Relation,
    report: &mut CheckResult,
) {
    let needs_right = !matches!(relation, Relation::Superset);
    let needs_left = !matches!(relation, Relation::Subset);
    let (local, other, required) = if file.path == left.file {
        (left, right, needs_right)
    } else if file.path == right.file {
        (right, left, needs_left)
    } else {
        return;
    };
    let observed = local.collect(file, report);
    let (opposite, related) = if file.path == other.file {
        let evidence = other.collect(file, report);
        if needs_left {
            differences(
                right,
                &evidence,
                left,
                &observed,
                &RelatedLocation::SameArtifact(observed.anchor.clone()),
                report,
            );
        }
        let related = RelatedLocation::SameArtifact(evidence.anchor.clone());
        (evidence, related)
    } else {
        let link = match files.read(&other.file) {
            Linked::Found(link) => Ok(link),
            Linked::Missing => Err("file does not exist".to_owned()),
            Linked::OutsideRoot => Err("file resolves outside the checkout".to_owned()),
            Linked::Unsupported(ext) => Err(format!("unsupported extension {ext}")),
            Linked::Unreadable(reason) => Err(reason),
            Linked::LimitReached => Err("linked file limit reached".to_owned()),
        };
        let link = match link {
            Ok(link) => link,
            Err(reason) => {
                report
                    .errors
                    .push(format!("{}: {reason}", other.label).into());
                return;
            }
        };
        let evidence = other.collect(
            &SourceFile {
                path: &link.path,
                source: &link.text,
                facts: &link.facts,
            },
            report,
        );
        let related = link.cited(evidence.anchor.clone());
        (evidence, related)
    };
    if required {
        differences(local, &observed, other, &opposite, &related, report);
    }
}

fn differences(
    local: &Scope,
    observed: &Evidence,
    other: &Scope,
    opposite: &Evidence,
    related: &RelatedLocation,
    report: &mut CheckResult,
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
        report.findings.push(Finding {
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
