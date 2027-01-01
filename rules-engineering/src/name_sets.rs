//! Compare names in independently selected sections and object declarations.
use std::{borrow::Cow, collections::HashSet, ops::Range, sync::Arc};

use omnicaliber_core::{
    artifacts::{
        headings::{HeadingArtifact, HeadingLocation},
        markdown::Document,
        structured::{Document as Data, StructuredData},
    },
    execution::{
        ExecutionError, Finding, RelatedLocation,
        linked_source::{
            Linked, LinkedFile, LinkedFiles, LiteralKind, MAX_COMPARISON_FILES, MAX_LINKED_FILES,
            SourceFile, comparison_overflow, has_source_facts, matches_member,
        },
        rule_executor::PreparedLinkedSource,
        run_results::{ComparisonSelection, SelectionFailure, TargetSelection},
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
    /// Maximum members per group and distinct peers per checked file.
    #[serde(default = "default_max_files")]
    #[schemars(range(min = 1, max = 64))]
    max_files: usize,
    comparisons: Vec<Comparison>,
}

#[derive(Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Comparison {
    /// Stable selector for a focused project policy case.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    id: Option<String>,
    left: Side,
    right: Side,
    relation: Relation,
    /// Use one Boolean for all components or one per component in capture order.
    #[serde(default = "default_case_sensitive")]
    case_sensitive: CaseSensitivity,
}

fn default_max_files() -> usize {
    MAX_LINKED_FILES
}

#[derive(Clone, Deserialize, Serialize, JsonSchema)]
#[serde(untagged)]
enum CaseSensitivity {
    All(bool),
    Components(Vec<bool>),
}

fn default_case_sensitive() -> CaseSensitivity {
    CaseSensitivity::All(true)
}

impl CaseSensitivity {
    fn key<'a>(&self, name: &'a [String]) -> Cow<'a, [String]> {
        if matches!(self, Self::All(true)) {
            return Cow::Borrowed(name);
        }
        Cow::Owned(
            name.iter()
                .enumerate()
                .map(|(index, part)| match self {
                    Self::Components(flags) if flags[index] => part.clone(),
                    _ => part.to_ascii_lowercase(),
                })
                .collect(),
        )
    }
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
    /// Checkout path or a group such as `specs/*.md`.
    file: String,
    select: Selector,
    /// Require at least one distinct name on this side.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    require_match: bool,
    /// Permit these names to occur only on this side.
    #[serde(default)]
    allow_extra: Vec<Exception>,
}

#[derive(Clone, Deserialize, Serialize, JsonSchema)]
#[serde(untagged, deny_unknown_fields)]
enum Exception {
    Name(Name),
    Explained { name: Name, reason: String },
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(untagged)]
enum Name {
    Single(String),
    Tuple(Vec<String>),
}

impl Exception {
    fn into_name(self, width: usize) -> Result<Vec<String>, String> {
        match self {
            Self::Explained { name, reason } if reason.trim().is_empty() => {
                Err(format!("allow_extra needs a nonblank reason for {name:?}"))
            }
            Self::Name(name) | Self::Explained { name, .. } => match name {
                Name::Single(name) if width == 1 => Ok(vec![name]),
                Name::Tuple(parts) if width > 1 && parts.len() == width => Ok(parts),
                _ => Err(format!(
                    "allow_extra needs a name with {width} component(s)"
                )),
            },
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
    Items {
        items_at: String,
    },
    Properties {
        keys_at: String,
    },
    Keys {
        keys: String,
    },
}

struct Scope {
    case_sensitive: CaseSensitivity,
    file: String,
    allowed: HashSet<Vec<String>>,
    select: Extractor,
    label: String,
    require_match: bool,
}

enum Extractor {
    Capture(Regex, Option<String>),
    Keys(String),
    Items(String),
    Properties(String),
}

impl Extractor {
    fn width(&self) -> usize {
        match self {
            Self::Capture(re, _) => re.captures_len() - 1,
            _ => 1,
        }
    }
}

impl Side {
    fn plain_text(&self) -> bool {
        !self.file.contains('*')
            && matches!(self.select, Selector::Capture { section: None, .. })
            && matches!(Format::from_path(&self.file), None | Some(Format::Text))
    }

    fn compile(self, case_sensitive: &CaseSensitivity) -> Result<Scope, String> {
        let path = &self.file;
        let leaf = path.rsplit('/').next().unwrap_or_default();
        let pattern = leaf.trim_start_matches("[0-9]");
        let directory = &path[..path.len() - leaf.len()];
        if directory.contains(['?', '[', ']', '*'])
            || pattern.contains(['?', '[', ']'])
            || (pattern != leaf && !pattern.starts_with("*."))
            || (path.contains('*')
                && (!pattern.starts_with("*.") || path.matches('*').count() != 1))
            || path.contains(['\\', ':'])
            || path.split('/').any(|s| matches!(s, "" | "." | ".."))
            || (!has_source_facts(path) && !self.plain_text())
        {
            return Err(format!(
                "expected a supported checkout-relative file, got {path:?}"
            ));
        }
        let (select, label) = match &self.select {
            Selector::Items { items_at: pointer } | Selector::Properties { keys_at: pointer } => {
                if !matches!(Format::from_path(path), Some(Format::Json | Format::Yaml)) {
                    return Err("structured selection requires JSON or YAML".into());
                }
                if (!pointer.is_empty() && !pointer.starts_with('/'))
                    || pointer
                        .split('~')
                        .skip(1)
                        .any(|part| !part.starts_with(['0', '1']))
                {
                    return Err(format!("invalid JSON Pointer {pointer:?}"));
                }
                if matches!(self.select, Selector::Items { .. }) {
                    (
                        Extractor::Items(pointer.clone()),
                        format!("{path} items at {pointer:?}"),
                    )
                } else {
                    (
                        Extractor::Properties(pointer.clone()),
                        format!("{path} keys at {pointer:?}"),
                    )
                }
            }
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
                if regex.captures_len() < 2 {
                    return Err("pattern must have at least one capture group".into());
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
        if let CaseSensitivity::Components(flags) = case_sensitive
            && flags.len() != select.width()
        {
            return Err(format!(
                "expected one case_sensitive flag per component (got {}, expected {})",
                flags.len(),
                select.width()
            ));
        }
        Ok(Scope {
            case_sensitive: case_sensitive.clone(),
            file: self.file,
            require_match: self.require_match,
            allowed: self
                .allow_extra
                .into_iter()
                .map(|exception| {
                    let name = exception.into_name(select.width())?;
                    Ok::<_, String>(case_sensitive.key(&name).into_owned())
                })
                .collect::<Result<_, _>>()?,
            select,
            label,
        })
    }
}

/// One configured comparison, before any members have been checked.
pub struct ComparisonPlan {
    /// Left and right checkout paths or patterns, in that order.
    pub paths: [String; 2],
    /// Digest of the normalized comparison used in selection evidence.
    pub configuration: String,
    /// Whether both sides declare exact text inputs.
    pub exact_text: bool,
    /// Either side needs a match, so the comparison needs both files.
    pub required: bool,
}

fn comparison_digest(options: &serde_json::Value) -> String {
    omnicaliber_core::artifacts::evidence::Snapshot::new(options.to_string().as_bytes())
        .digest()
        .to_owned()
}

/// Checkout paths in configuration order for discovery, coverage and audits.
///
/// # Errors
/// Rejects malformed comparisons and invalid checkout paths.
pub fn comparison_paths(
    options: &serde_json::Value,
) -> Result<(usize, Vec<ComparisonPlan>), String> {
    let mut options: Options =
        serde_json::from_value(options.clone()).map_err(|e| e.to_string())?;
    Definition::validate(&mut options)?;
    let mut pairs = Vec::new();
    for pair in options.comparisons {
        let normalized = serde_json::to_value(&pair).map_err(|error| error.to_string())?;
        pairs.push(ComparisonPlan {
            configuration: comparison_digest(&normalized),
            required: pair.left.require_match || pair.right.require_match,
            exact_text: pair.left.plain_text() && pair.right.plain_text(),
            paths: [pair.left.file, pair.right.file],
        });
    }
    Ok((options.max_files, pairs))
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
                    "Check any member to compare both sets. A path such as `specs/*.md` combines all matching files in that directory. Each ASCII digit range before the star requires one leading digit. Findings cite the file where the name occurs. Set `options.max_files` from 1 to 64 (default 32) to bound each group and the distinct peers across comparisons for one checked file.",
                    "Use `equal`, `subset` or `superset` from left to right. Names match exactly by default. Set `case_sensitive` to false on a comparison to ignore ASCII case in every component, including exceptions. For mixed case rules, supply one Boolean per capture in order. Give a comparison an `id` to select it in a policy case. On each side, `allow_extra` accepts strings, arrays of captures or objects with `name` and `reason`.",
                    "An exact path with a pattern and no section can read plain UTF-8 text, including .env.example or an extensionless inventory. Name either file explicitly to start the comparison when discovery skips it.",
                    "Compare all regex captures in order per match, optionally under a unique Markdown heading. Use `items_at` or `keys_at` with a JSON Pointer in YAML or JSON. Use `keys` for a named JavaScript, TypeScript or TSX object or Python dictionary. Later writes through a simple alias can make the registry ambiguous. Unresolved keys prevent claims of absence on that side.",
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
            semantics: "4".into(),
        }
    }

    fn text_inputs(options: &Options) -> Vec<String> {
        options
            .comparisons
            .iter()
            .flat_map(|pair| [&pair.left, &pair.right])
            .filter(|side| side.plain_text())
            .map(|side| side.file.clone())
            .collect()
    }

    fn comparison_limit(options: &Options) -> Option<usize> {
        Some(options.max_files)
    }

    fn validate(options: &mut Options) -> Result<(), String> {
        if !(1..=MAX_COMPARISON_FILES).contains(&options.max_files) {
            return Err(format!(
                "max_files must be between 1 and {MAX_COMPARISON_FILES}"
            ));
        }
        if options.comparisons.is_empty() {
            return Err("expected at least one comparison".into());
        }
        let mut ids = HashSet::new();
        for pair in &options.comparisons {
            if let Some(id) = &pair.id
                && (id.trim().is_empty() || !ids.insert(id))
            {
                return Err(format!(
                    "expected distinct nonblank comparison IDs, got {id:?}"
                ));
            }
            let left = pair.left.clone().compile(&pair.case_sensitive)?;
            let right = pair.right.clone().compile(&pair.case_sensitive)?;
            if left.select.width() != right.select.width() {
                return Err("both sides must select the same number of components".into());
            }
        }
        Ok(())
    }
    fn prepare(options: Options) -> Result<Self::Prepared, String> {
        let mut pairs = Vec::new();
        for (index, pair) in options.comparisons.into_iter().enumerate() {
            pairs.push(PreparedPair {
                limit: options.max_files,
                index,
                options: serde_json::to_value(&pair).map_err(|error| error.to_string())?,
                left: pair.left.compile(&pair.case_sensitive)?,
                right: pair.right.compile(&pair.case_sensitive)?,
                relation: pair.relation,
            });
        }
        Ok(PreparedLinkedSource(Arc::new(
            move |file, files, suppressions| {
                let mut report = CheckResult::default();
                let mut matched = false;
                for pair in &pairs {
                    if matches_member(&pair.left.file, file.path)
                        || matches_member(&pair.right.file, file.path)
                    {
                        matched = true;
                        let start = report.target_selections.len();
                        let errors = report.errors.len();
                        compare(file, files, pair, suppressions, &mut report);
                        for selection in &mut report.target_selections[start..] {
                            selection.comparison = Some(ComparisonSelection {
                                index: pair.index,
                                completed: report.errors.len() == errors,
                            });
                        }
                    }
                }
                if !matched {
                    files.report_empty_targets("no comparisons for this path");
                }
                report
            },
        )))
    }
}

#[derive(Default)]
struct Evidence {
    anchor: Range<usize>,
    names: Vec<(Vec<String>, Range<usize>)>,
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
    fn read(path: &str, files: &dyn LinkedFiles, limit: usize) -> Result<Arc<LinkedFile>, String> {
        match files.read(path) {
            Linked::Found(link) => Ok(link),
            Linked::Missing => Err("file does not exist".to_owned()),
            Linked::OutsideRoot => Err("file resolves outside the checkout".to_owned()),
            Linked::Unsupported(ext) => Err(format!("unsupported extension {ext}")),
            Linked::Unreadable(reason) => Err(reason),
            Linked::LimitReached => Err(comparison_overflow(path, limit, "distinct peers")),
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
                    let parts = captures
                        .iter()
                        .skip(1)
                        .flatten()
                        .filter(|m| !m.is_empty())
                        .collect::<Vec<_>>();
                    if parts.len() == self.select.width() {
                        let range = parts.iter().fold(parts[0].range(), |r, m| {
                            r.start.min(m.start())..r.end.max(m.end())
                        });
                        result.names.push((
                            parts.iter().map(|m| m.as_str().to_owned()).collect(),
                            span.start + range.start..span.start + range.end,
                        ));
                    } else if result.problems.is_empty() {
                        result.problems.push("missing or empty capture".into());
                    }
                }
            }
            Extractor::Items(pointer) | Extractor::Properties(pointer) => {
                let data = if Format::from_path(file.path) == Some(Format::Yaml) {
                    Data::parse_yaml(file.source)?
                } else {
                    Data::parse_unique_json(file.source)?
                };
                let container = data
                    .value()
                    .pointer(pointer)
                    .ok_or("missing structured path")?;
                result.anchor = data.location(pointer);
                if matches!(self.select, Extractor::Items(_)) {
                    for (index, item) in container
                        .as_array()
                        .ok_or("expected a list")?
                        .iter()
                        .enumerate()
                    {
                        if let Some(name) = item.as_str() {
                            result.names.push((
                                vec![name.to_owned()],
                                data.location(&format!("{pointer}/{index}")),
                            ));
                        } else {
                            result
                                .problems
                                .push(format!("expected a string at {pointer}/{index}"));
                        }
                    }
                } else {
                    for (key, span) in data.object_keys(pointer)? {
                        result.names.push((vec![key.to_owned()], span));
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
                        result.names.push((vec![name.clone()], span.clone()));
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

    fn collect(
        &self,
        file: &SourceFile<'_>,
        files: &dyn LinkedFiles,
        pair: &PreparedPair,
        side: &str,
        report: &mut CheckResult,
    ) -> Inventory {
        let first_error = report.errors.len();
        let mut inventory = Inventory::default();
        let paths = if self.file.contains('*') {
            match files.members(&self.file, pair.limit).and_then(|mut paths| {
                if matches_member(&self.file, file.path)
                    && !paths.iter().any(|path| path == file.path)
                {
                    paths.push(file.path.to_owned());
                }
                if paths.len() > pair.limit {
                    return Err(comparison_overflow(&self.file, pair.limit, "files"));
                }
                Ok(paths)
            }) {
                Ok(paths) if !paths.is_empty() => paths,
                result => {
                    let error = result.err().unwrap_or_else(|| "no matching files".into());
                    report
                        .errors
                        .push(format!("{}: {error}", self.label).into());
                    if matches_member(&self.file, file.path) {
                        vec![file.path.to_owned()]
                    } else {
                        vec![]
                    }
                }
            }
        } else {
            vec![self.file.clone()]
        };
        for path in paths {
            let link = if path == file.path {
                None
            } else {
                match Self::read(&path, files, pair.limit) {
                    Ok(link) => Some(link),
                    Err(error) => {
                        report
                            .errors
                            .push(format!("{} ({path}): {error}", self.label).into());
                        continue;
                    }
                }
            };
            let peer = link.as_ref().map(|link| SourceFile {
                format: Format::from_path(&link.path).unwrap_or(Format::Text),
                path: &link.path,
                source: &link.text,
                facts: &link.facts,
            });
            let evidence = self
                .extract(peer.as_ref().unwrap_or(file))
                .unwrap_or_else(|problem| Evidence {
                    problems: vec![problem],
                    ..Evidence::default()
                });
            for problem in &evidence.problems {
                report
                    .errors
                    .push(format!("{} ({path}): {problem}", self.label).into());
            }
            inventory.known.extend(
                evidence
                    .names
                    .iter()
                    .map(|(name, _)| self.case_sensitive.key(name).into_owned()),
            );
            inventory.members.push(Member { link, evidence });
        }
        inventory.incomplete = report.errors.len() > first_error;
        self.record_selection(pair, side, &inventory, first_error, report);
        inventory
    }

    fn record_selection(
        &self,
        pair: &PreparedPair,
        side: &str,
        inventory: &Inventory,
        first_error: usize,
        report: &mut CheckResult,
    ) {
        let selector = match pair.options.get("id") {
            Some(id) => format!("comparisons[{id}].{side}"),
            None => format!("comparisons[{}].{side}", pair.index),
        };
        let configuration = comparison_digest(&pair.options);
        if let Some(error) = report.errors.get_mut(first_error) {
            error.selection_failure = Some(Box::new(SelectionFailure::Unavailable {
                index: pair.index,
                configuration,
                selector,
                file: self.file.clone(),
            }));
        } else {
            let selected = inventory.known.len();
            let selection = TargetSelection {
                comparison: None,
                rule: omnicaliber_core::rule_id::RuleId::from_static(ID),
                selector,
                file: Some(self.file.clone()),
                selected,
                excluded: None,
                suppressed: 0,
                require_match: self.require_match,
                configuration,
            };
            if self.require_match && selected == 0 {
                report.errors.push(ExecutionError {
                    selection_failure: Some(Box::new(SelectionFailure::Empty(selection.clone()))),
                    ..ExecutionError::from(format!(
                        "{} ({}): require_match selected 0 names",
                        selection.selector, self.label
                    ))
                });
            }
            report.target_selections.push(selection);
        }
    }
}

#[derive(Default)]
struct Inventory {
    members: Vec<Member>,
    known: HashSet<Vec<String>>,
    incomplete: bool,
}

struct Member {
    link: Option<Arc<LinkedFile>>,
    evidence: Evidence,
}

impl Member {
    fn anchor(&self) -> RelatedLocation {
        let span = self.evidence.anchor.clone();
        match &self.link {
            Some(link) => link.cited(span),
            None => RelatedLocation::SameArtifact(span),
        }
    }
}

struct PreparedPair {
    limit: usize,
    index: usize,
    left: Scope,
    right: Scope,
    relation: Relation,
    options: serde_json::Value,
}

impl PreparedPair {
    fn runs_with(&self, settings: &serde_json::Value, required: usize) -> bool {
        settings["max_files"]
            .as_u64()
            .is_some_and(|limit| limit >= required as u64)
            && settings["comparisons"].as_array().is_some_and(|pairs| {
                pairs
                    .iter()
                    .any(|other| same_evaluation(&self.options, other))
            })
    }
}

// Both objects have the same normalized fields except for the optional test ID.
fn same_evaluation(left: &serde_json::Value, right: &serde_json::Value) -> bool {
    left.as_object().is_some_and(|fields| {
        fields
            .iter()
            .all(|(key, value)| key == "id" || right.get(key) == Some(value))
    })
}

fn required_files(left: &Inventory, right: &Inventory) -> usize {
    let peers = left
        .members
        .iter()
        .chain(&right.members)
        .filter_map(|member| member.link.as_ref().map(|link| link.path.as_str()))
        .collect::<HashSet<_>>();
    peers.len().max(left.members.len()).max(right.members.len())
}

fn compare(
    file: &SourceFile<'_>,
    files: &dyn LinkedFiles,
    pair: &PreparedPair,
    suppressions: &Suppressions,
    report: &mut CheckResult,
) {
    let left = pair.left.collect(file, files, pair, "left", report);
    let right = pair.right.collect(file, files, pair, "right", report);
    let required = required_files(&left, &right);
    let checked = |path: &str| {
        files.checks_separately(path, ID, &|settings| pair.runs_with(settings, required))
    };
    // The first checked member owns occurrences in files outside the run.
    let members = left.members.iter().chain(&right.members);
    let owner = !members
        .filter_map(|m| m.link.as_ref())
        .any(|link| link.path.as_str() < file.path && checked(&link.path));
    let revision = std::cell::LazyCell::new(|| {
        omnicaliber_core::artifacts::evidence::Snapshot::new(file.source.as_bytes())
    });
    let mut direction =
        |local: &Scope, observed: &Inventory, other: &Scope, opposite: &Inventory| {
            if opposite.incomplete {
                return;
            }
            let Some(target) = opposite
                .members
                .iter()
                .find(|m| m.link.is_none())
                .or_else(|| opposite.members.first())
            else {
                return;
            };
            for member in &observed.members {
                let Some(link) = &member.link else {
                    differences(
                        local,
                        &member.evidence,
                        other,
                        opposite,
                        &target.anchor(),
                        |finding| {
                            if !suppressions.suppressed(file.source, ID, finding.span.start) {
                                report.findings.push(finding);
                            }
                        },
                    );
                    continue;
                };
                if !owner || checked(&link.path) {
                    continue;
                }
                let directives = match link.suppressions(suppressions) {
                    Ok(directives) => directives,
                    Err(reason) => {
                        report
                            .errors
                            .push(format!("{}: {reason}", link.path).into());
                        continue;
                    }
                };
                let related = match target.anchor() {
                    RelatedLocation::SameArtifact(span) => RelatedLocation::CrossArtifact {
                        artifact: omnicaliber_core::artifacts::evidence::ArtifactRef {
                            project: "checkout".into(),
                            path: file.path.into(),
                            revision: revision.digest().into(),
                        },
                        anchor: Some(span),
                    },
                    location => location,
                };
                let mut findings = Vec::new();
                differences(
                    local,
                    &member.evidence,
                    other,
                    opposite,
                    &related,
                    |finding| {
                        if !directives.suppressed(link.text.as_ref(), ID, finding.span.start) {
                            findings.push(finding);
                        }
                    },
                );
                if !findings.is_empty()
                    && let Err(reason) = files.report_peer(link.clone(), findings)
                {
                    report
                        .errors
                        .push(format!("{}: {reason}", link.path).into());
                }
            }
        };
    if !matches!(pair.relation, Relation::Superset) {
        direction(&pair.left, &left, &pair.right, &right);
    }
    if !matches!(pair.relation, Relation::Subset) {
        direction(&pair.right, &right, &pair.left, &left);
    }
}

fn differences(
    local: &Scope,
    observed: &Evidence,
    other: &Scope,
    opposite: &Inventory,
    related: &RelatedLocation,
    mut emit: impl FnMut(Finding),
) {
    for (name, span) in &observed.names {
        let key = local.case_sensitive.key(name);
        if opposite.known.contains(key.as_ref()) || local.allowed.contains(key.as_ref()) {
            continue;
        }
        let display = match name.as_slice() {
            [single] => format!("{single:?}"),
            tuple => format!("{tuple:?}"),
        };
        emit(Finding {
            rule_id: omnicaliber_core::rule_id::RuleId::from_static(ID),
            finding_code: Some("missing-name".into()),
            reference_type: None,
            structured: None,
            message: format!("{display} is missing from {}", other.label),
            span: span.clone(),
            related: vec![related.clone()],
            frequency: None,
            confidence: None,
            fix: None,
        });
    }
}
