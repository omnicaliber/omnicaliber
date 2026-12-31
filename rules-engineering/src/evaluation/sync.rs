//! `omnicaliber-sync` directives over a file's comments and declarations and
//! the files they link (ADR 0052).
//!
//! A value directive sits directly above a declaration and compares its typed
//! value with a declaration in the target. A block, between
//! `omnicaliber-sync-begin` and `omnicaliber-sync-end`, links lines to a target
//! file or to a region between `omnicaliber-label` and `omnicaliber-label-end`.
//! With a base revision, a block that changed while its target didn't is
//! reported (co-change).
use std::{collections::BTreeMap, ops::Range, sync::Arc};

use omnicaliber_core::{
    artifacts::{evidence::Snapshot, text::SourceComment},
    execution::{
        Finding, RelatedLocation,
        linked_source::{
            BaseFile, BaseRevision, Declaration, Kind, Linked, LinkedFile, LinkedFiles,
            LiteralKind, SourceFacts, SourceFile, Value, has_source_facts,
        },
    },
    finding_management::suppressions::Suppressions,
    rules::CheckResult,
};

const RULE: &str = "omnicaliber/sync";
const PREFIX: &str = "omnicaliber-sync";
const LABEL: &str = "omnicaliber-label";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Link<'a> {
    target: &'a str,
    local: Option<&'a str>,
    unordered: bool,
}

fn parse_link(text: &str) -> Result<Directive<'_>, String> {
    let rest = text.strip_prefix("unordered ");
    let text = rest.unwrap_or(text).trim();
    let (local, target) = match text.split_once(" -> ") {
        Some((local, target)) => (
            Some(
                one(local.trim(), "local path")?
                    .strip_prefix('.')
                    .ok_or("start a local key path with a dot")?,
            ),
            target,
        ),
        None => (None, text),
    };
    Ok(Directive::Value(Link {
        target: one(target.trim(), "target")?,
        local,
        unordered: rest.is_some(),
    }))
}

/// One parsed directive comment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Directive<'a> {
    /// `omnicaliber-sync: target` above a declaration.
    Value(Link<'a>),
    /// `omnicaliber-sync-begin: target` opening a block.
    Begin(&'a str),
    /// `omnicaliber-sync-end` closing a block.
    End,
    /// `omnicaliber-label: name` opening a labeled region.
    Label(&'a str),
    /// `omnicaliber-label-end` closing a labeled region.
    LabelEnd,
}

/// A directive or label region between an opening and a closing comment.
#[derive(Clone, Debug)]
pub(crate) struct Region<'a> {
    /// The block's target or the label's name.
    pub(crate) name: &'a str,
    /// The opening comment's line.
    pub(crate) opening: Range<usize>,
    /// The lines strictly between the opening and the closing comment.
    pub(crate) content: Range<usize>,
}

/// Blocks and labels in one file, and the comments that don't pair up.
#[derive(Default)]
pub(crate) struct Regions<'a> {
    pub(crate) blocks: Vec<Region<'a>>,
    labels: Vec<Region<'a>>,
    /// Malformed or unpaired comments, with why.
    pub(crate) problems: Vec<(Range<usize>, String)>,
    /// Labels opened but never closed, by name.
    unclosed_labels: Vec<&'a str>,
}

/// Resolve attached value directives using the same syntax as the forward check.
#[must_use]
pub fn value_targets(path: &str, facts: &SourceFacts) -> Vec<(usize, String)> {
    facts
        .declarations
        .iter()
        .flat_map(|facts| &facts.declarations)
        .flat_map(|decl| &decl.leading_comments)
        .filter_map(|fragment| {
            let Directive::Value(raw) = parse(&fragment.text)?.ok()? else {
                return None;
            };
            let (target, _) = resolved(path, raw.target)?;
            Some((fragment.span.start, target))
        })
        .collect()
}

/// Report directives that are malformed, that name no unique target, whose
/// linked values differ, or whose block changed without its target. A target
/// that can't be read for a reason the author can't fix in this file is an
/// execution failure instead.
#[must_use]
pub fn check(
    file: &SourceFile<'_>,
    files: &dyn LinkedFiles,
    suppressions: &Suppressions,
) -> CheckResult {
    let mut report = CheckResult::default();
    let attached = check_values(file, files, &mut report);
    if files.incoming().is_some() {
        report
            .findings
            .retain(|finding| !suppressions.suppressed(file.source, RULE, finding.span.start));
        return report;
    }
    let regions = regions(file.source, &file.facts.comments);
    for (span, message) in &regions.problems {
        report.findings.push(finding(
            "malformed",
            message.clone(),
            span.clone(),
            Vec::new(),
        ));
    }
    for comment in &file.facts.comments {
        // The text can start on a line below the comment's opening delimiter.
        let text = file
            .source
            .get(comment.start..)
            .map_or(0, |rest| rest.find(comment.text.trim()).unwrap_or_default());
        if matches!(parse(&comment.text), Some(Ok(Directive::Value(_))))
            && !attached.contains(&line(file.source, comment.start + text))
        {
            report.findings.push(finding(
                "unattached",
                "this sync directive isn't directly above a declaration, so it links nothing"
                    .into(),
                line_span(file.source, comment.start),
                Vec::new(),
            ));
        }
    }
    let mut co_change = CoChange::new(files);
    for block in &regions.blocks {
        check_block(file, files, &regions, block, &mut co_change, &mut report);
    }
    report
        .findings
        .retain(|finding| !suppressions.suppressed(file.source, RULE, finding.span.start));
    // Whether a block has a co-change finding depends on the base. A directive that
    // one change needed is still there for the next, so count it as used.
    for block in &regions.blocks {
        let _ = suppressions.suppressed(file.source, RULE, block.opening.start);
    }
    report
}

/// `None` for ordinary comments, otherwise the directive or why it is
/// malformed.
fn parse(text: &str) -> Option<Result<Directive<'_>, String>> {
    let text = text.trim();
    let word = text.split_whitespace().next()?;
    if !word.starts_with(PREFIX) && !word.starts_with(LABEL) {
        return None;
    }
    let argument = |keyword: &str| {
        text.strip_prefix(keyword)
            .and_then(|rest| rest.strip_prefix(':'))
            .map(str::trim)
    };
    let directive = if let Some(target) = argument(PREFIX) {
        parse_link(target)
    } else if let Some(target) = argument(&format!("{PREFIX}-begin")) {
        one(target, "target").map(Directive::Begin)
    } else if let Some(name) = argument(LABEL) {
        one(name, "label").map(Directive::Label)
    } else if text == format!("{PREFIX}-end") {
        Ok(Directive::End)
    } else if text == format!("{LABEL}-end") {
        Ok(Directive::LabelEnd)
    } else {
        let word = word.trim_end_matches(':');
        Err(format!(
            "`{word}` isn't a sync directive; write `{PREFIX}: path#name` above a declaration, or `{PREFIX}-begin: path#label` and `{PREFIX}-end` around a block"
        ))
    };
    Some(directive)
}

/// A directive's single target or label name.
fn one<'a>(argument: &'a str, what: &str) -> Result<&'a str, String> {
    match argument.split_whitespace().count() {
        0 => Err(format!("this directive names no {what}")),
        1 => Ok(argument),
        _ => Err(format!(
            "this directive names more than one {what}: `{argument}`"
        )),
    }
}

/// Pair begin and end comments into blocks and label comments into regions.
pub(crate) fn regions<'a>(source: &str, comments: &'a [SourceComment]) -> Regions<'a> {
    let mut regions = Regions::default();
    let mut block: Option<(&'a str, Range<usize>)> = None;
    let mut label: Option<(&'a str, Range<usize>)> = None;
    for comment in comments {
        let span = line_span(source, comment.start);
        let Some(directive) = parse(&comment.text) else {
            continue;
        };
        match directive {
            Err(message) => regions.problems.push((span, message)),
            Ok(Directive::Value(_)) => {}
            Ok(Directive::Begin(target)) => {
                if let Some((_, open)) = block.replace((target, span)) {
                    regions.problems.push((
                        open,
                        format!("this block isn't closed before the next `{PREFIX}-begin`"),
                    ));
                }
            }
            Ok(Directive::End) => match block.take() {
                Some((name, opening)) => regions.blocks.push(Region {
                    name,
                    content: between(source, &opening, &span),
                    opening,
                }),
                None => regions.problems.push((
                    span,
                    format!("`{PREFIX}-end` has no matching `{PREFIX}-begin`"),
                )),
            },
            Ok(Directive::Label(name)) => {
                if let Some((name, open)) = label.replace((name, span)) {
                    regions.unclosed_labels.push(name);
                    regions.problems.push((
                        open,
                        format!("label `{name}` isn't closed before the next `{LABEL}`"),
                    ));
                }
            }
            Ok(Directive::LabelEnd) => match label.take() {
                Some((name, opening)) => regions.labels.push(Region {
                    name,
                    content: between(source, &opening, &span),
                    opening,
                }),
                None => regions
                    .problems
                    .push((span, format!("`{LABEL}-end` has no matching `{LABEL}`"))),
            },
        }
    }
    if let Some((_, open)) = block {
        regions
            .problems
            .push((open, format!("this block has no matching `{PREFIX}-end`")));
    }
    if let Some((name, open)) = label {
        regions.unclosed_labels.push(name);
        regions.problems.push((
            open,
            format!("label `{name}` has no matching `{LABEL}-end`"),
        ));
    }
    regions
}

/// The lines strictly between the opening and the closing comment lines.
fn between(source: &str, opening: &Range<usize>, closing: &Range<usize>) -> Range<usize> {
    let start = (opening.end + 1).min(source.len());
    let end = line_start(source, closing.start).max(start);
    start..end
}

/// A target split into its root-relative path and optional `#name`, or the
/// finding that explains why it can't be resolved.
fn target<'a>(
    file: &SourceFile<'_>,
    target: &'a str,
    span: &Range<usize>,
    report: &mut CheckResult,
) -> Option<(String, Option<&'a str>)> {
    let (path, name) = match target.split_once('#') {
        Some((path, name)) => (path, Some(name)),
        None => (target, None),
    };
    if path.is_empty() || name == Some("") {
        report.findings.push(finding(
            "malformed",
            format!("`{target}` needs a file path and an optional `#name`"),
            span.clone(),
            Vec::new(),
        ));
        return None;
    }
    match resolve(file.path, path) {
        Resolved::File(path) => Some((path, name)),
        Resolved::Outside => {
            report.findings.push(finding(
                "outside-root",
                format!("`{target}` points outside the checkout"),
                span.clone(),
                Vec::new(),
            ));
            None
        }
        Resolved::NoFile => {
            report.findings.push(finding(
                "malformed",
                format!("`{target}` names a directory, not a file"),
                span.clone(),
                Vec::new(),
            ));
            None
        }
    }
}

fn check_values(
    file: &SourceFile<'_>,
    files: &dyn LinkedFiles,
    report: &mut CheckResult,
) -> std::collections::BTreeSet<usize> {
    let mut attached = std::collections::BTreeSet::new();
    for declaration in file
        .facts
        .declarations
        .iter()
        .flat_map(|declarations| &declarations.declarations)
    {
        for fragment in &declaration.leading_comments {
            if let Some(Ok(Directive::Value(target))) = parse(&fragment.text) {
                if files
                    .incoming()
                    .is_some_and(|starts| !starts.contains(&fragment.span.start))
                {
                    continue;
                }
                attached.insert(line(file.source, fragment.span.start));
                let before = report.findings.len();
                let errors = report.errors.len();
                let skipped_read = check_value(
                    file,
                    files,
                    declaration,
                    target,
                    fragment.span.clone(),
                    report,
                );
                let destination = resolved(file.path, target.target);
                let outcome = if report.errors.len() > errors {
                    "failed"
                } else {
                    report
                        .findings
                        .get(before)
                        .and_then(|finding| finding.finding_code.as_deref())
                        .unwrap_or("equal")
                };
                files.checked(omnicaliber_core::execution::linked_source::ValueCheck {
                    span: fragment.span.clone(),
                    name: destination
                        .as_ref()
                        .and_then(|(_, name)| *name)
                        .unwrap_or(&declaration.name)
                        .into(),
                    snapshot: (skipped_read.is_none()
                        && destination
                            .as_ref()
                            .is_some_and(|(path, _)| path == file.path))
                    .then(|| Snapshot::new(file.source.as_bytes())),
                    target: destination.map(|(path, _)| path),
                    skipped_read,
                    outcome: outcome.into(),
                });
            }
        }
    }
    attached
}

#[derive(Debug, PartialEq)]
enum Comparable<'a> {
    Scalar(&'a Value),
    Sequence(Vec<&'a Value>),
    Set(Vec<&'a Value>),
}

impl Comparable<'_> {
    fn difference(
        &self,
        other: &Self,
        unordered: bool,
        file: &str,
        local_name: &str,
        path: &str,
        name: &str,
    ) -> Option<String> {
        let left = format!("`{file}#{local_name}`");
        let right = format!("`{path}#{name}`");
        let summary = match (self, other) {
            (Self::Sequence(a), Self::Sequence(b)) if !unordered => {
                if a == b {
                    return None;
                }
                let index = a.iter().zip(b).take_while(|(x, y)| x == y).count();
                let at = |items: &[&Value]| {
                    items.get(index).map_or_else(
                        || "ends here".into(),
                        |v| format!("has {}", describe(v, false)),
                    )
                };
                let order = if a.len() == b.len() && self.count_differences(other).is_empty() {
                    " (same values in a different order)"
                } else {
                    ""
                };
                format!(
                    "First difference at index {index}: {left} {}, {right} {}{order}",
                    at(a),
                    at(b)
                )
            }
            (Self::Sequence(_) | Self::Set(_), Self::Sequence(_) | Self::Set(_)) => {
                const LIMIT: usize = 4;
                let differences = self.count_differences(other);
                if differences.is_empty() {
                    return None;
                }
                let mut summary = Vec::new();
                for (value, [a, b]) in differences.iter().take(LIMIT) {
                    let value = describe(value, false);
                    summary.push(match (*a, *b) {
                        (1, 0) => format!("{value} appears in {left} and is missing from {right}"),
                        (0, 1) => format!("{value} appears in {right} and is missing from {left}"),
                        _ => format!("Count of {value}: {a} in {left}, {b} in {right}"),
                    });
                }
                if differences.len() > LIMIT {
                    let omitted = differences.len() - LIMIT;
                    let noun = if omitted == 1 { "value" } else { "values" };
                    summary.push(format!("{omitted} more differing {noun} omitted"));
                }
                summary.join(". ")
            }
            _ => {
                if self == other {
                    return None;
                }
                let typed = matches!((self, other), (Self::Scalar(a), Self::Scalar(b)) if std::mem::discriminant(*a) != std::mem::discriminant(*b));
                return Some(format!(
                    "`{local_name}` is {} here but {} in {right}",
                    self.display(typed),
                    other.display(typed)
                ));
            }
        };
        Some(format!(
            "{summary}. {left} = {}, {right} = {}",
            self.display(false),
            other.display(false)
        ))
    }

    fn count_differences<'a>(&'a self, other: &'a Self) -> BTreeMap<&'a Value, [usize; 2]> {
        let mut counts = BTreeMap::new();
        for (side, collection) in [self, other].into_iter().enumerate() {
            match collection {
                Self::Sequence(items) | Self::Set(items) => {
                    for &value in items {
                        let count = &mut counts.entry(value).or_insert([0, 0])[side];
                        if matches!(collection, Self::Set(_)) {
                            *count = 1;
                        } else {
                            *count += 1;
                        }
                    }
                }
                Self::Scalar(_) => unreachable!(),
            }
        }
        counts.retain(|_, [a, b]| a != b);
        counts
    }

    fn display(&self, typed: bool) -> String {
        match self {
            Self::Scalar(value) => describe(value, typed),
            Self::Sequence(items) | Self::Set(items) => {
                let values = items
                    .iter()
                    .map(|item| describe(item, false))
                    .collect::<Vec<_>>();
                let prefix = if matches!(self, Self::Set(_)) {
                    "set "
                } else {
                    ""
                };
                format!("{prefix}[{}]", values.join(", "))
            }
        }
    }
}

struct Selection<'a> {
    value: Comparable<'a>,
    span: Range<usize>,
}

struct Problem {
    code: &'static str,
    reason: String,
    span: Range<usize>,
}

impl Problem {
    fn message(&self, subject: &str) -> String {
        if self.code == "not-literal" {
            format!("{subject} isn't a literal value ({})", self.reason)
        } else {
            format!("{subject}: {}", self.reason)
        }
    }
}

fn scalar<'a>(kind: &'a LiteralKind, declarations: &'a [Declaration]) -> Result<&'a Value, String> {
    match kind {
        LiteralKind::Leaf(Value::NotEvaluable(reason)) => Err(reason.clone()),
        LiteralKind::Leaf(value) => Ok(value),
        LiteralKind::Spread => Err("sequence spread".into()),
        LiteralKind::Reference { name, binding } => {
            let Some(binding) = binding.and_then(|index| declarations.get(index)) else {
                return Err(format!("unresolved reference to '{name}'"));
            };
            match &binding.value {
                Value::NotEvaluable(reason) => Err(format!("reference to '{name}': {reason}")),
                value => Ok(value),
            }
        }
        _ => Err("expected a scalar literal".into()),
    }
}

fn keys(path: &str) -> Option<Vec<String>> {
    let mut keys = Vec::new();
    let mut key = String::new();
    let mut chars = path.chars();
    while let Some(c) = chars.next() {
        match c {
            '.' => keys.push(std::mem::take(&mut key)),
            '\\' => match chars.next()? {
                escaped @ ('.' | '\\') => key.push(escaped),
                _ => return None,
            },
            _ => key.push(c),
        }
    }
    keys.push(key);
    Some(keys)
}

fn select<'a>(
    decl: &'a Declaration,
    declarations: &'a [Declaration],
    path: Option<&str>,
    unordered: bool,
) -> Result<Selection<'a>, Problem> {
    let parts = &decl.parts;
    let mut span = decl
        .value_span
        .clone()
        .unwrap_or_else(|| decl.name_span.clone());
    let unknown = |span, reason: String| Problem {
        code: "not-literal",
        reason,
        span,
    };
    let selection_keys = path
        .map(|path| {
            keys(path).ok_or_else(|| Problem {
                code: "malformed",
                reason: "invalid key escape".into(),
                span: span.clone(),
            })
        })
        .transpose()?;
    if parts.is_empty() {
        if let Value::NotEvaluable(reason) = &decl.value {
            return Err(unknown(span, reason.clone()));
        }
        if path.is_some() || unordered {
            return Err(unknown(span, "expected a collection".into()));
        }
        return Ok(Selection {
            value: Comparable::Scalar(&decl.value),
            span,
        });
    }
    let mut index = 0;
    if let Some(keys) = selection_keys {
        for key in keys {
            if !matches!(parts[index].kind, LiteralKind::Object) {
                return Err(unknown(span, "expected an object or dictionary".into()));
            }
            let mut found = None;
            for (i, part) in parts
                .iter()
                .enumerate()
                .filter(|(_, p)| p.parent == Some(index))
            {
                let Some(name) = &part.key else {
                    return Err(unknown(
                        part.span.clone(),
                        "dynamic property or unpacking could override the key".into(),
                    ));
                };
                if name == &key && found.replace(i).is_some() {
                    return Err(Problem {
                        code: "ambiguous-name",
                        reason: format!("duplicate key {key:?}"),
                        span: part.span.clone(),
                    });
                }
            }
            index = found.ok_or_else(|| Problem {
                code: "missing-name",
                reason: format!("missing key {key:?}"),
                span: span.clone(),
            })?;
            span = parts[index].span.clone();
        }
    }
    let resolve = |kind| scalar(kind, declarations);
    let kind = &parts[index].kind;
    let value = if matches!(kind, LiteralKind::Array | LiteralKind::Set) {
        let items = parts
            .iter()
            .filter(|p| p.parent == Some(index))
            .map(|p| resolve(&p.kind).map_err(|reason| unknown(p.span.clone(), reason)))
            .collect::<Result<Vec<_>, _>>()?;
        if matches!(kind, LiteralKind::Set) {
            Comparable::Set(items)
        } else {
            Comparable::Sequence(items)
        }
    } else {
        let value = resolve(kind).map_err(|reason| unknown(span.clone(), reason))?;
        if unordered {
            return Err(unknown(span, "unordered requires a sequence".into()));
        }
        Comparable::Scalar(value)
    };
    Ok(Selection { value, span })
}

fn select_target<'a>(
    linked: &'a LinkedFile,
    path: &str,
    name: &str,
    unordered: bool,
    span: &Range<usize>,
    report: &mut CheckResult,
) -> Option<Selection<'a>> {
    let Some(declarations) = &linked.facts.declarations else {
        report.errors.push(
            format!(
                "`{path}#{name}`: no first-party omnicaliber/declarations@1 provider reads `.{}` files",
                extension(path)
            )
            .into(),
        );
        return None;
    };
    let (root, path_keys) = match name.split_once('.') {
        Some((root, keys))
            if declarations
                .declarations
                .iter()
                .any(|decl| decl.kind != Kind::Key && decl.name == root) =>
        {
            (root, Some(keys))
        }
        _ => (name, None),
    };
    let target = find(linked, declarations, path, root, span, report)?;
    match select(target, &declarations.declarations, path_keys, unordered) {
        Ok(value) => Some(value),
        Err(problem) => {
            report.findings.push(finding(
                problem.code,
                problem.message(&format!("`{name}` in `{path}`")),
                span.clone(),
                vec![linked.cited(problem.span)],
            ));
            None
        }
    }
}

/// Return the reason for skipping a read, if the local side already decided the outcome.
fn check_value(
    file: &SourceFile<'_>,
    files: &dyn LinkedFiles,
    declaration: &Declaration,
    directive: Link<'_>,
    span: Range<usize>,
    report: &mut CheckResult,
) -> Option<&'static str> {
    let Some((path, name)) = target(file, directive.target, &span, report) else {
        return Some("invalid target");
    };
    let name = name.unwrap_or(&declaration.name);
    if let Some(facts) = &file.facts.declarations
        && !facts.errors.is_empty()
    {
        report.errors.push(
            format!(
                "{} has parse errors: {}",
                file.path,
                facts.errors.join("; ")
            )
            .into(),
        );
        return Some("local parse errors");
    }
    let local_name = directive.local.map_or_else(
        || declaration.name.clone(),
        |key| format!("{}.{key}", declaration.name),
    );
    let local = match select(
        declaration,
        &file.facts.declarations.as_ref()?.declarations,
        directive.local,
        directive.unordered,
    ) {
        Ok(value) => value,
        Err(problem) => {
            report.findings.push(finding(
                problem.code,
                problem.message(&format!("`{local_name}`")),
                span,
                vec![RelatedLocation::SameArtifact(problem.span)],
            ));
            return Some(if problem.code == "not-literal" {
                "local value is not literal"
            } else {
                "invalid local selection"
            });
        }
    };
    let linked = open(
        file,
        files,
        &path,
        "omnicaliber/declarations@1",
        &span,
        report,
    )?;
    let remote = select_target(&linked, &path, name, directive.unordered, &span, report)?;
    let message = local.value.difference(
        &remote.value,
        directive.unordered,
        file.path,
        &local_name,
        &path,
        name,
    )?;
    let related = vec![
        RelatedLocation::SameArtifact(local.span),
        linked.cited(remote.span),
    ];
    report
        .findings
        .push(finding("value-mismatch", message, span, related));
    None
}

/// Check that a block's target exists and, with a base revision, that the
/// target changed whenever the block did.
fn check_block(
    file: &SourceFile<'_>,
    files: &dyn LinkedFiles,
    regions: &Regions<'_>,
    block: &Region<'_>,
    co_change: &mut CoChange<'_>,
    report: &mut CheckResult,
) {
    if let Some(located) = locate(file, files, regions, block, report) {
        co_change.check(
            file,
            regions,
            block,
            &located.file,
            located.label,
            located.region,
            report,
        );
    }
}

/// A block's target file and region.
pub(crate) struct Located<'a> {
    pub(crate) file: Arc<LinkedFile>,
    pub(crate) label: Option<&'a str>,
    /// The target region in `file.text`: a label's lines, or the whole file.
    pub(crate) region: Range<usize>,
}

/// The block's target region, or `None` after reporting why it can't be
/// found.
pub(crate) fn locate<'a>(
    file: &SourceFile<'_>,
    files: &dyn LinkedFiles,
    regions: &Regions<'_>,
    block: &Region<'a>,
    report: &mut CheckResult,
) -> Option<Located<'a>> {
    let span = &block.opening;
    let (path, label) = target(file, block.name, span, report)?;
    let linked = open(file, files, &path, "comment", span, report)?;
    let current = match label {
        None => 0..linked.text.len(),
        Some(label) => {
            let found = if path == file.path {
                labeled(regions, label)
            } else {
                let source = &linked.text;
                labeled(&self::regions(source, &linked.facts.comments), label)
            };
            match found {
                Labeled::One(content) => content,
                Labeled::None { unclosed } => {
                    let message = if unclosed {
                        format!("`{path}` opens label `{label}` but never closes it")
                    } else if linked.facts.comments.is_empty()
                        && linked.facts.declarations.is_some()
                        && extension(&path) == "json"
                    {
                        format!(
                            "`{path}` is JSON, which has no comments, so it can't hold label `{label}`"
                        )
                    } else {
                        format!("`{path}` has no `{LABEL}: {label}` region")
                    };
                    report.findings.push(finding(
                        "missing-name",
                        message,
                        span.clone(),
                        Vec::new(),
                    ));
                    return None;
                }
                Labeled::Several(spans) => {
                    report.findings.push(finding(
                        "ambiguous-name",
                        format!(
                            "`{path}` labels `{label}` {} times, so the link is ambiguous",
                            spans.len()
                        ),
                        span.clone(),
                        spans.into_iter().map(|span| linked.cited(span)).collect(),
                    ));
                    return None;
                }
            }
        }
    };
    Some(Located {
        file: linked,
        label,
        region: current,
    })
}

/// Base-revision state shared by every block in one checked file.
struct CoChange<'a> {
    files: &'a dyn LinkedFiles,
    revision: Option<BaseRevision>,
    /// Whether an unresolved base was already reported for this file.
    reported: bool,
    /// Files at the base, by current path, extracted once.
    bases: BTreeMap<String, Result<Option<Arc<Based>>, String>>,
}

/// A file as it was at the base revision.
struct Based {
    path: String,
    text: Arc<str>,
    facts: SourceFacts,
}

/// Whether a block or label is unchanged since the base, and if not, why.
enum Change {
    Unchanged,
    Changed,
    /// Added since the base, so there's nothing to compare with.
    New,
}

impl<'a> CoChange<'a> {
    fn new(files: &'a dyn LinkedFiles) -> Self {
        Self {
            files,
            revision: None,
            reported: false,
            bases: BTreeMap::new(),
        }
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "one block's checked file, target, and regions"
    )]
    fn check(
        &mut self,
        file: &SourceFile<'_>,
        regions: &Regions<'_>,
        block: &Region<'_>,
        linked: &LinkedFile,
        label: Option<&str>,
        current: Range<usize>,
        report: &mut CheckResult,
    ) {
        let revision = self
            .revision
            .get_or_insert_with(|| self.files.base_revision())
            .clone();
        let (reference, commit) = match revision {
            // A deliberate omission that the stage records as an input.
            BaseRevision::NotSupplied => return,
            BaseRevision::Unresolved { reference, reason } => {
                if !std::mem::replace(&mut self.reported, true) {
                    report.errors.push(
                        format!("co-change incomplete: base `{reference}` couldn't be resolved: {reason}")
                            .into(),
                    );
                }
                return;
            }
            BaseRevision::Resolved { reference, commit } => (reference, commit),
        };
        let incomplete = |report: &mut CheckResult, reason: String| {
            report.errors.push(
                format!(
                    "co-change incomplete for `{}` in `{}`: {reason}",
                    block.name, file.path
                )
                .into(),
            );
        };
        let block_change = match self.block_change(file, regions, block) {
            Ok(change) => change,
            Err(reason) => return incomplete(report, reason),
        };
        if !matches!(block_change, Change::Changed) {
            return;
        }
        let target_change = match self.target_change(linked, label, &current) {
            Ok(change) => change,
            Err(reason) => return incomplete(report, reason),
        };
        if !matches!(target_change, Change::Unchanged) {
            return;
        }
        let short = commit.get(..12).unwrap_or(&commit);
        let region = label.map_or_else(
            || format!("`{}`", linked.path),
            |label| format!("`{}#{label}`", linked.path),
        );
        report.findings.push(finding(
            "not-updated",
            format!("this block changed since base `{reference}` ({short}), but {region} didn't"),
            block.opening.clone(),
            vec![
                RelatedLocation::SameArtifact(block.content.clone()),
                linked.cited(current),
            ],
        ));
    }

    /// `path` at the base revision, extracted once.
    fn based(&mut self, path: &str) -> Result<Option<Arc<Based>>, String> {
        if let Some(based) = self.bases.get(path) {
            return based.clone();
        }
        let based = match self.files.base(path) {
            BaseFile::Absent => Ok(None),
            BaseFile::Unreadable(reason) => Err(format!("`{path}` at the base: {reason}")),
            BaseFile::Found {
                path: earlier,
                text,
            } => self
                .files
                .base_facts(path, &earlier, &text)
                .map_err(|error| format!("`{earlier}` at the base: {error}"))?
                .map(|facts| {
                    Some(Arc::new(Based {
                        path: earlier.clone(),
                        text: text.clone(),
                        facts,
                    }))
                })
                .ok_or_else(|| format!("no first-party provider reads `{earlier}` at the base")),
        };
        self.bases.insert(path.to_owned(), based.clone());
        based
    }

    /// Compare a block with the block that links the same target at the
    /// base, pairing blocks with the same target in source order.
    fn block_change(
        &mut self,
        file: &SourceFile<'_>,
        regions: &Regions<'_>,
        block: &Region<'_>,
    ) -> Result<Change, String> {
        // Pair by resolved target, so respelling a directive's path is a
        // directive-only edit.
        let key = resolved(file.path, block.name);
        let Some(based) = self.based(file.path)? else {
            let moved = self.moved_from(|based| {
                self::regions(&based.text, &based.facts.comments)
                    .blocks
                    .iter()
                    .any(|region| resolved(&based.path, region.name) == key)
            })?;
            return match moved {
                Some(path) => Err(format!(
                    "`{}` is new since the base, and `{path}`, deleted since then, had the same block, so it may have moved",
                    file.path
                )),
                None => Ok(Change::New),
            };
        };
        let now: Vec<&str> = regions
            .blocks
            .iter()
            .filter(|region| resolved(file.path, region.name) == key)
            .map(|region| &file.source[region.content.clone()])
            .collect();
        let index = regions
            .blocks
            .iter()
            .filter(|region| resolved(file.path, region.name) == key)
            .position(|region| region.opening == block.opening)
            .unwrap_or_default();
        // At the base, the block linked the target under its earlier path.
        let earlier_key = match &key {
            Some((path, label)) => Some((
                self.based(path)?
                    .map_or_else(|| path.clone(), |target| target.path.clone()),
                *label,
            )),
            None => None,
        };
        let earlier = self::regions(&based.text, &based.facts.comments);
        let previous: Vec<_> = earlier
            .blocks
            .iter()
            .filter(|region| {
                let target = resolved(&based.path, region.name);
                target == key || target == earlier_key
            })
            .collect();
        let before: Vec<&str> = previous
            .iter()
            .map(|region| &based.text[region.content.clone()])
            .collect();
        pair(&now, &before, index, previous.len())
    }

    /// Compare the target region with the same region at the base.
    fn target_change(
        &mut self,
        linked: &LinkedFile,
        label: Option<&str>,
        current: &Range<usize>,
    ) -> Result<Change, String> {
        let Some(based) = self.based(&linked.path)? else {
            let Some(label) = label else {
                return Ok(Change::New);
            };
            let moved = self.moved_from(|based| {
                matches!(
                    labeled(&regions(&based.text, &based.facts.comments), label),
                    Labeled::One(_)
                )
            })?;
            return match moved {
                Some(path) => Err(format!(
                    "`{}` is new since the base, and `{path}`, deleted since then, had label `{label}`, so it may have moved",
                    linked.path
                )),
                None => Ok(Change::New),
            };
        };
        let previous = match label {
            None => 0..based.text.len(),
            Some(label) => match labeled(&regions(&based.text, &based.facts.comments), label) {
                Labeled::One(content) => content,
                Labeled::None { .. } => return Ok(Change::New),
                Labeled::Several(_) => {
                    return Err(format!(
                        "`{}` labeled `{label}` more than once at the base",
                        based.path
                    ));
                }
            },
        };
        Ok(compare(
            &linked.text[current.clone()],
            &based.text[previous],
        ))
    }
}

impl CoChange<'_> {
    /// A file deleted since the base that `matches`, which makes a new file
    /// an ambiguous move rather than an addition.
    fn moved_from(&mut self, matches: impl Fn(&Based) -> bool) -> Result<Option<String>, String> {
        let deleted: Vec<String> = self
            .files
            .deleted()?
            .into_iter()
            .filter(|path| has_source_facts(path))
            .collect();
        if deleted.len() > MAX_DELETED {
            return Err(format!(
                "{} files that hold comments were deleted since the base, too many to rule out a move",
                deleted.len()
            ));
        }
        for path in deleted {
            if self.based(&path)?.is_some_and(|based| matches(&based)) {
                return Ok(Some(path));
            }
        }
        Ok(None)
    }
}

/// Pair the block at `index` among the blocks that link one target now with
/// those that linked it at the base. Unchanged blocks pair by content first,
/// so adding or removing a block beside them leaves them unchanged; the rest
/// pair in source order only when their counts match.
fn pair(now: &[&str], before: &[&str], index: usize, at_base: usize) -> Result<Change, String> {
    let mut used = vec![false; before.len()];
    let mut unchanged = vec![false; now.len()];
    for (position, text) in now.iter().enumerate() {
        let same = (0..before.len()).find(|&earlier| {
            !used[earlier] && matches!(compare(text, before[earlier]), Change::Unchanged)
        });
        if let Some(earlier) = same {
            used[earlier] = true;
            unchanged[position] = true;
        }
    }
    if unchanged[index] {
        return Ok(Change::Unchanged);
    }
    let remaining_now: Vec<usize> = (0..now.len()).filter(|&i| !unchanged[i]).collect();
    let remaining_before: Vec<usize> = (0..before.len()).filter(|&i| !used[i]).collect();
    if remaining_before.is_empty() {
        return Ok(Change::New);
    }
    if remaining_now.len() != remaining_before.len() {
        return Err(format!(
            "{} blocks link it now and {at_base} did at the base, and {} of them changed, so they can't be paired",
            now.len(),
            remaining_now.len()
        ));
    }
    let position = remaining_now
        .iter()
        .position(|&i| i == index)
        .unwrap_or_default();
    Ok(compare(now[index], before[remaining_before[position]]))
}

/// Most deleted files read to rule out a move.
const MAX_DELETED: usize = 64;

/// A block target as a root-relative path and label, for pairing blocks.
fn resolved<'a>(from: &str, target: &'a str) -> Option<(String, Option<&'a str>)> {
    let (path, label) = match target.split_once('#') {
        Some((path, label)) => (path, Some(label)),
        None => (target, None),
    };
    match resolve(from, path) {
        Resolved::File(path) => Some((path, label)),
        Resolved::Outside | Resolved::NoFile => None,
    }
}

fn compare(current: &str, base: &str) -> Change {
    if current.replace("\r\n", "\n") == base.replace("\r\n", "\n") {
        Change::Unchanged
    } else {
        Change::Changed
    }
}

/// How many regions carry one label.
enum Labeled {
    One(Range<usize>),
    None { unclosed: bool },
    Several(Vec<Range<usize>>),
}

fn labeled(regions: &Regions<'_>, label: &str) -> Labeled {
    let found: Vec<_> = regions
        .labels
        .iter()
        .filter(|region| region.name == label)
        .collect();
    match found.as_slice() {
        [] => Labeled::None {
            unclosed: regions.unclosed_labels.contains(&label),
        },
        [region] => Labeled::One(region.content.clone()),
        several => Labeled::Several(
            several
                .iter()
                .map(|region| region.opening.clone())
                .collect(),
        ),
    }
}

/// The linked file, or `None` after reporting why it can't be compared.
fn open(
    file: &SourceFile<'_>,
    files: &dyn LinkedFiles,
    path: &str,
    capability: &str,
    span: &Range<usize>,
    report: &mut CheckResult,
) -> Option<Arc<LinkedFile>> {
    let linked = if path == file.path {
        Linked::Found(Arc::new(LinkedFile {
            path: path.to_owned(),
            snapshot: Snapshot::new(file.source.as_bytes()),
            text: file.source.into(),
            facts: file.facts.clone(),
        }))
    } else {
        files.read(path)
    };
    match linked {
        Linked::Found(linked) => Some(linked),
        Linked::Missing => {
            report.findings.push(finding(
                "missing-file",
                format!("`{path}` doesn't exist"),
                span.clone(),
                Vec::new(),
            ));
            None
        }
        Linked::OutsideRoot => {
            report.findings.push(finding(
                "outside-root",
                format!("`{path}` resolves outside the checkout"),
                span.clone(),
                Vec::new(),
            ));
            None
        }
        Linked::Unsupported(extension) => {
            report.errors.push(
                format!(
                    "`{path}`: no first-party {capability} provider reads `.{extension}` files"
                )
                .into(),
            );
            None
        }
        Linked::Unreadable(error) => {
            report
                .errors
                .push(format!("`{path}` couldn't be read: {error}").into());
            None
        }
        Linked::LimitReached => {
            report.errors.push(
                format!(
                    "`{path}`: this file links more than {} other files",
                    omnicaliber_core::execution::linked_source::MAX_LINKED_FILES
                )
                .into(),
            );
            None
        }
    }
}

/// The one declaration named `name`, or `None` after reporting why there isn't one.
fn find<'a>(
    linked: &LinkedFile,
    declarations: &'a omnicaliber_core::execution::linked_source::Declarations,
    path: &str,
    name: &str,
    span: &Range<usize>,
    report: &mut CheckResult,
) -> Option<&'a Declaration> {
    if !declarations.errors.is_empty() {
        report.errors.push(
            format!(
                "`{path}` has parse errors: {}",
                declarations.errors.join("; ")
            )
            .into(),
        );
        return None;
    }
    let matches: Vec<_> = declarations
        .declarations
        .iter()
        .filter(|candidate| candidate.name == name)
        .collect();
    match matches.as_slice() {
        [] => {
            report.findings.push(finding(
                "missing-name",
                format!("`{path}` declares no `{name}`"),
                span.clone(),
                Vec::new(),
            ));
            None
        }
        [target] => Some(*target),
        several => {
            report.findings.push(finding(
                "ambiguous-name",
                format!(
                    "`{path}` declares `{name}` {} times, so the link is ambiguous",
                    several.len()
                ),
                span.clone(),
                several
                    .iter()
                    .map(|target| {
                        linked.cited(
                            target
                                .value_span
                                .clone()
                                .unwrap_or(target.name_span.clone()),
                        )
                    })
                    .collect(),
            ));
            None
        }
    }
}

/// Resolve a directive path to a normalized path relative to the checkout
/// root, or `None` when it leaves the root.
enum Resolved {
    File(String),
    /// `..` climbs above the checkout root.
    Outside,
    /// The path names the root itself, such as `/` or `.`.
    NoFile,
}

fn resolve(from: &str, path: &str) -> Resolved {
    let mut segments: Vec<&str> = Vec::new();
    let relative = if let Some(rooted) = path.strip_prefix('/') {
        rooted
    } else {
        segments.extend(from.split('/'));
        segments.pop();
        path
    };
    for segment in relative.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                if segments.pop().is_none() {
                    return Resolved::Outside;
                }
            }
            segment => segments.push(segment),
        }
    }
    if segments.is_empty() {
        Resolved::NoFile
    } else {
        Resolved::File(segments.join("/"))
    }
}

fn extension(path: &str) -> &str {
    path.rsplit_once('.').map_or("", |(_, extension)| extension)
}

fn describe(value: &Value, typed: bool) -> String {
    let (kind, text) = match value {
        Value::String(text) => (
            "the string",
            serde_json::to_string(text).unwrap_or_else(|_| text.clone()),
        ),
        Value::Number(number) => ("the number", number.clone()),
        Value::Boolean(value) => ("the boolean", value.to_string()),
        Value::Null => ("", "null".into()),
        Value::NotEvaluable(reason) => ("", format!("not evaluable ({reason})")),
    };
    if typed && !kind.is_empty() {
        format!("{kind} {text}")
    } else {
        text
    }
}

fn line(source: &str, offset: usize) -> usize {
    source
        .get(..offset)
        .map_or(0, |prefix| prefix.matches('\n').count())
}

fn line_start(source: &str, offset: usize) -> usize {
    source
        .get(..offset)
        .and_then(|prefix| prefix.rfind('\n'))
        .map_or(0, |newline| newline + 1)
}

/// From `offset` to the end of its line, without the newline.
fn line_span(source: &str, offset: usize) -> Range<usize> {
    let end = source
        .get(offset..)
        .and_then(|rest| rest.find('\n'))
        .map_or(source.len(), |newline| offset + newline);
    offset..end
}

fn finding(
    check: &'static str,
    message: String,
    span: Range<usize>,
    related: Vec<RelatedLocation>,
) -> Finding {
    Finding {
        rule_id: omnicaliber_core::rule_id::RuleId::from_static(RULE),
        finding_code: Some(check.into()),
        reference_type: None,
        structured: None,
        message,
        span,
        related,
        frequency: None,
        confidence: None,
        fix: None,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "fixtures are known to parse")]
mod tests {
    use super::*;
    use omnicaliber_core::execution::linked_source::linked_file;
    use std::collections::BTreeMap;

    #[derive(Default)]
    struct Files {
        current: BTreeMap<&'static str, &'static str>,
        /// `None`: no base supplied. `Some`: files at the base, by current path.
        base: Option<BTreeMap<&'static str, &'static str>>,
    }

    impl LinkedFiles for Files {
        fn read(&self, path: &str) -> Linked {
            match self.current.get(path) {
                Some(source) => linked_file(path, source),
                None => Linked::Missing,
            }
        }
        fn base_revision(&self) -> BaseRevision {
            match &self.base {
                None => BaseRevision::NotSupplied,
                Some(_) => BaseRevision::Resolved {
                    reference: "main".into(),
                    commit: "0123456789abcdef".into(),
                },
            }
        }
        fn base(&self, path: &str) -> BaseFile {
            match self.base.as_ref().and_then(|base| base.get(path)) {
                Some(text) => BaseFile::Found {
                    path: path.into(),
                    text: (*text).into(),
                },
                None => BaseFile::Absent,
            }
        }
    }

    fn run_with(path: &str, source: &str, files: &Files) -> CheckResult {
        let facts: SourceFacts =
            omnicaliber_core::execution::linked_source::source_facts(path, source)
                .unwrap()
                .unwrap();
        let file = SourceFile {
            format: omnicaliber_core::formats::Format::from_path(path).unwrap(),
            path,
            source,
            facts: &facts,
        };
        let suppressions = Suppressions::from_comments(source, facts.comments.iter().cloned());
        check(&file, files, &suppressions)
    }

    fn run(path: &str, source: &str, files: &[(&'static str, &'static str)]) -> CheckResult {
        run_with(
            path,
            source,
            &Files {
                current: files.iter().copied().collect(),
                base: None,
            },
        )
    }

    fn checks(result: &CheckResult) -> Vec<&str> {
        result
            .findings
            .iter()
            .map(|finding| finding.finding_code.as_deref().unwrap())
            .collect()
    }

    const TS: &str = "export const MAX_UPLOAD_BYTES = 10_000_000;\nexport const NAME = 'a\\x62';\n";

    #[test]
    fn equal_values_across_languages_pass() {
        let result = run(
            "server/limits.rs",
            "// omnicaliber-sync: /web/limits.ts#MAX_UPLOAD_BYTES\npub const MAX_UPLOAD_BYTES: u64 = 10 * 1_000_000;\n// omnicaliber-sync: ../web/limits.ts\nconst NAME: &str = \"ab\";\n",
            &[("web/limits.ts", TS)],
        );
        assert_eq!(checks(&result), ["not-literal"], "{result:?}");
        let result = run(
            "server/limits.rs",
            "// omnicaliber-sync: /web/limits.ts\npub const MAX_UPLOAD_BYTES: u64 = 10000000;\n",
            &[("web/limits.ts", TS)],
        );
        assert!(
            result.findings.is_empty() && result.errors.is_empty(),
            "{result:?}"
        );
    }

    #[test]
    fn mismatches_cite_both_values() {
        let result = run(
            "limits.py",
            "# omnicaliber-sync: limits.json#upload.max_bytes\nMAX = 1000\n",
            &[("limits.json", r#"{"upload": {"max_bytes": "1000"}}"#)],
        );
        assert_eq!(checks(&result), ["value-mismatch"]);
        let finding = &result.findings[0];
        assert_eq!(
            finding.message,
            "`MAX` is the number 1000 here but the string \"1000\" in `limits.json#upload.max_bytes`"
        );
        assert_eq!(finding.related.len(), 2);
    }

    #[test]
    fn each_broken_link_has_a_distinct_outcome() {
        let source = "# omnicaliber-sync: missing.yaml\nA = 1\n# omnicaliber-sync: c.json#nope\nB = 1\n# omnicaliber-sync: c.json#twice\nC = 1\n# omnicaliber-sync: ../../out.yaml\nD = 1\n# omnicaliber-sync-start: c.yaml\nE = 1\n";
        let result = run(
            "a/b.py",
            source,
            &[("a/c.json", r#"{"twice": 1, "twice": 2}"#)],
        );
        assert_eq!(
            checks(&result),
            [
                "missing-file",
                "missing-name",
                "ambiguous-name",
                "outside-root",
                "malformed"
            ]
        );
        let result = run(
            "a.py",
            "# omnicaliber-sync: x.go#A\nA = 1\n",
            &[("x.go", "")],
        );
        assert!(result.findings.is_empty());
        assert!(result.errors[0].message.contains("`.go`"), "{result:?}");
        let result = run(
            "a.py",
            "# omnicaliber-sync: notes.md#A\nA = 1\n",
            &[("notes.md", "# A\n")],
        );
        assert!(result.findings.is_empty());
        assert!(
            result.errors[0].message.contains("declarations@1"),
            "{result:?}"
        );
    }

    #[test]
    fn directives_must_sit_above_a_declaration_and_can_be_suppressed() {
        let result = run(
            "a.rs",
            "fn f() {}\n// omnicaliber-sync: b.rs\n\nconst A: u8 = 1;\n",
            &[],
        );
        assert_eq!(checks(&result), ["unattached"]);
        let result = run(
            "a.rs",
            "// omnicaliber-disable-next-line omnicaliber/sync\n// omnicaliber-sync: b.rs\nconst A: u8 = 1;\n",
            &[],
        );
        assert!(result.findings.is_empty(), "{result:?}");
        assert!(
            run("a.rs", "// keep in sync with b.rs\nconst A: u8 = 1;\n", &[])
                .findings
                .is_empty()
        );
    }

    #[test]
    fn paths_resolve_from_the_root_or_the_file() {
        let file = |from, path| match resolve(from, path) {
            Resolved::File(path) => path,
            Resolved::Outside => "<outside>".into(),
            Resolved::NoFile => "<no file>".into(),
        };
        assert_eq!(file("a/b/c.rs", "/x/y.ts"), "x/y.ts");
        assert_eq!(file("a/b/c.rs", "../y.ts"), "a/y.ts");
        assert_eq!(file("c.rs", "./y.ts"), "y.ts");
        assert_eq!(file("c.rs", "../y.ts"), "<outside>");
        assert_eq!(file("a/c.rs", "/"), "<no file>");
        assert_eq!(file("a/c.rs", ".."), "<no file>");
    }

    const EVENTS: &str = "# omnicaliber-sync-begin: /docs/events.md#event-list\nEVENTS = [\"created\", \"deleted\"]\n# omnicaliber-sync-end\n";
    const EVENTS_CHANGED: &str = "# omnicaliber-sync-begin: /docs/events.md#event-list\nEVENTS = [\"created\", \"deleted\", \"archived\"]\n# omnicaliber-sync-end\n";
    const DOCS: &str = "# Events\n\n<!-- omnicaliber-label: event-list -->\n- `created`\n- `deleted`\n<!-- omnicaliber-label-end -->\n";
    const DOCS_CHANGED: &str = "# Events\n\n<!-- omnicaliber-label: event-list -->\n- `created`\n- `deleted`\n- `archived`\n<!-- omnicaliber-label-end -->\n";

    fn co_change(
        source: &'static str,
        target: &'static str,
        base: &[(&'static str, &'static str)],
    ) -> CheckResult {
        run_with(
            "server/events.py",
            source,
            &Files {
                current: [("docs/events.md", target)].into(),
                base: Some(base.iter().copied().collect()),
            },
        )
    }

    #[test]
    fn blocks_check_their_targets_exist() {
        assert!(
            run("server/events.py", EVENTS, &[("docs/events.md", DOCS)])
                .findings
                .is_empty()
        );
        let result = run(
            "server/events.py",
            EVENTS,
            &[("docs/events.md", "<!-- omnicaliber-label: event-list -->\n")],
        );
        assert_eq!(checks(&result), ["missing-name"]);
        assert!(
            result.findings[0].message.contains("never closes"),
            "{result:?}"
        );
        let result = run(
            "server/events.py",
            EVENTS,
            &[(
                "docs/events.md",
                "<!-- omnicaliber-label: event-list -->\na\n<!-- omnicaliber-label-end -->\n<!-- omnicaliber-label: event-list -->\nb\n<!-- omnicaliber-label-end -->\n",
            )],
        );
        assert_eq!(checks(&result), ["ambiguous-name"]);
        assert_eq!(
            checks(&run("server/events.py", EVENTS, &[])),
            ["missing-file"]
        );
        let result = run(
            "a.py",
            "# omnicaliber-sync-begin: b.md\nA = 1\n# omnicaliber-sync-end\n# omnicaliber-sync-end\n# omnicaliber-label: x\n",
            &[("b.md", "")],
        );
        assert_eq!(checks(&result), ["malformed", "malformed"], "{result:?}");
    }

    #[test]
    fn a_changed_block_needs_a_changed_target() {
        let base = [("server/events.py", EVENTS), ("docs/events.md", DOCS)];
        let result = co_change(EVENTS_CHANGED, DOCS, &base);
        assert_eq!(checks(&result), ["not-updated"], "{result:?}");
        assert!(
            result.findings[0]
                .message
                .contains("`docs/events.md#event-list`")
        );
        assert_eq!(result.findings[0].related.len(), 2);
        // Both sides changed.
        assert!(
            co_change(EVENTS_CHANGED, DOCS_CHANGED, &base)
                .findings
                .is_empty()
        );
        // Respelling the directive's path is a directive-only edit; changing
        // the block as well still fires.
        let respelled = "# omnicaliber-sync-begin: ../docs/events.md#event-list\nEVENTS = [\"created\", \"deleted\"]\n# omnicaliber-sync-end\n";
        let respelled_base = [("server/events.py", respelled), ("docs/events.md", DOCS)];
        assert!(co_change(EVENTS, DOCS, &respelled_base).findings.is_empty());
        assert_eq!(
            checks(&co_change(EVENTS_CHANGED, DOCS, &respelled_base)),
            ["not-updated"]
        );
        // Pointing the block at a different target makes a new pair.
        let retargeted = "# omnicaliber-sync-begin: /docs/other.md\nEVENTS = [\"created\", \"deleted\"]\n# omnicaliber-sync-end\n";
        assert!(
            co_change(
                EVENTS_CHANGED,
                DOCS,
                &[("server/events.py", retargeted), ("docs/events.md", DOCS)]
            )
            .findings
            .is_empty()
        );
        // A new pair: the block or the label didn't exist at the base.
        assert!(
            co_change(EVENTS_CHANGED, DOCS, &[("docs/events.md", DOCS)])
                .findings
                .is_empty()
        );
        assert!(
            co_change(
                EVENTS_CHANGED,
                DOCS,
                &[
                    ("server/events.py", "EVENTS = []\n"),
                    ("docs/events.md", DOCS)
                ]
            )
            .findings
            .is_empty()
        );
        assert!(
            co_change(
                EVENTS_CHANGED,
                DOCS,
                &[
                    ("server/events.py", EVENTS),
                    ("docs/events.md", "# Events\n")
                ]
            )
            .findings
            .is_empty()
        );
        // Without a base, co-change doesn't run.
        assert!(
            run(
                "server/events.py",
                EVENTS_CHANGED,
                &[("docs/events.md", DOCS)]
            )
            .findings
            .is_empty()
        );
    }

    #[test]
    fn unpairable_blocks_leave_co_change_incomplete() {
        let twice = "# omnicaliber-sync-begin: /docs/events.md#event-list\nA = 1\n# omnicaliber-sync-end\n# omnicaliber-sync-begin: /docs/events.md#event-list\nB = 1\n# omnicaliber-sync-end\n";
        let result = co_change(
            twice,
            DOCS,
            &[("server/events.py", EVENTS), ("docs/events.md", DOCS)],
        );
        assert!(result.findings.is_empty(), "{result:?}");
        assert_eq!(result.errors.len(), 2, "{result:?}");
        assert!(result.errors[0].message.contains("can't be paired"));
    }

    #[test]
    fn a_block_added_beside_an_unchanged_one_is_new() {
        let added = format!(
            "{EVENTS}# omnicaliber-sync-begin: /docs/events.md#event-list\nB = 1\n# omnicaliber-sync-end\n"
        );
        let added: &'static str = Box::leak(added.into_boxed_str());
        let result = co_change(
            added,
            DOCS,
            &[("server/events.py", EVENTS), ("docs/events.md", DOCS)],
        );
        assert!(result.findings.is_empty(), "{result:?}");
        assert!(result.errors.is_empty(), "{result:?}");
    }

    #[test]
    fn whole_file_targets_compare_the_whole_file() {
        let source =
            "// omnicaliber-sync-begin: schema.json\nconst A = 1;\n// omnicaliber-sync-end\n";
        let changed =
            "// omnicaliber-sync-begin: schema.json\nconst A = 2;\n// omnicaliber-sync-end\n";
        let files = |schema: &'static str| Files {
            current: [("schema.json", schema)].into(),
            base: Some([("a.ts", source), ("schema.json", "{}")].into()),
        };
        assert_eq!(
            checks(&run_with("a.ts", changed, &files("{}"))),
            ["not-updated"]
        );
        assert!(
            run_with("a.ts", changed, &files("{\"a\": 2}"))
                .findings
                .is_empty()
        );
        let result = run_with(
            "a.ts",
            "// omnicaliber-sync-begin: schema.json#a\nconst A = 1;\n// omnicaliber-sync-end\n",
            &files("{}"),
        );
        assert!(result.findings[0].message.contains("JSON"), "{result:?}");
    }
}
