//! Turn dead suppression directives into `omnicaliber/unused-suppression` findings.
//!
//! The bookkeeping lives in [`Suppressions`];
//! this is the surfacing layer the research recommends (Ruff's `RUF100`,
//! `RuboCop`'s `RedundantCopDisableDirective`): a built-in rule ID so the result
//! inherits severity, `--explain`, and autofix instead of a bespoke engine flag.
//! Each capability calls this at its seam, once every other rule has run against
//! the shared suppression instance, so every fired directive is already recorded.
use std::collections::HashSet;
use std::ops::Range;

use crate::artifacts::text::TextSource;
use crate::execution::Finding;
use crate::execution::fix::{Edit, Fix, FixSafety};
use crate::finding_management::suppressions::Suppressions;

/// The rule's stable identifier, used to gate emission and to self-suppress.
pub const ID: &str = "omnicaliber/unused-suppression";

/// Rules that another stage ran over the same file, such as plugin workers, and
/// how they used its directives.
#[derive(Clone, Debug, Default)]
pub struct OtherStage {
    /// Rules that finished, so a directive naming one can be judged.
    pub completed: Vec<String>,
    /// Rules that didn't finish. Any bare directive might have hidden one of
    /// their findings.
    pub failed: Vec<String>,
    /// Suppressed findings: the rule, and the byte offset in the document.
    pub suppressed: Vec<(String, usize)>,
}

impl OtherStage {
    /// Add the record of one more stage over the same file.
    pub fn extend(&mut self, other: Self) {
        self.completed.extend(other.completed);
        self.failed.extend(other.failed);
        self.suppressed.extend(other.suppressed);
    }

    /// The same record for text embedded in the file. Each pair maps a range of
    /// the embedded text to a range of the file.
    #[must_use]
    pub fn within(&self, mappings: &[(Range<usize>, Range<usize>)]) -> Self {
        let offset = |original: usize| {
            mappings.iter().find_map(|(derived, source)| {
                source
                    .contains(&original)
                    .then(|| derived.start + (original - source.start))
            })
        };
        Self {
            suppressed: self
                .suppressed
                .iter()
                .filter_map(|(rule, original)| Some((rule.clone(), offset(*original)?)))
                .collect(),
            ..self.clone()
        }
    }
}

/// Append `omnicaliber/unused-suppression` findings for directives that fired nothing.
///
/// A no-op unless `omnicaliber/unused-suppression` is among `rule_ids`. Judges each directive
/// only against the other rules that actually ran, so a directive naming a rule
/// absent from this run is left alone rather than reported as stale. `other`
/// adds the rules and uses of another stage over the same document.
///
/// Takes rule identifiers rather than `Rule` values so this layer stays free of
/// `crate::rules` (see `finding_management_isolation` in `pup.ron`).
pub fn append(
    findings: &mut Vec<Finding>,
    document: &(impl TextSource + ?Sized),
    suppressions: &Suppressions,
    rule_ids: &[&str],
    other: Option<&OtherStage>,
) {
    if !rule_ids.contains(&ID) {
        return;
    }
    // Judge directives against the other rules that ran; exclude the checker
    // itself so a directive is never measured against omnicaliber/unused-suppression.
    let mut active: HashSet<&str> = rule_ids.iter().copied().filter(|id| *id != ID).collect();
    let mut bare_unjudged = false;
    if let Some(other) = other {
        active.extend(other.completed.iter().map(String::as_str));
        bare_unjudged = !other.failed.is_empty();
        for (rule, offset) in &other.suppressed {
            // The query records which directives the finding used.
            let _ = suppressions.suppressed(document, rule, *offset);
        }
    }
    let source = document.source();
    for unused in suppressions.unused(&active) {
        if bare_unjudged && unused.dead_rules.is_empty() {
            continue;
        }
        // Honor an explicit `disable omnicaliber/unused-suppression`, so a project can carry a
        // deliberately dead directive. Explicit-only: a blanket disable must not
        // hide the very dead directive this would report.
        if suppressions.suppressed_explicitly(document, ID, unused.span.start) {
            continue;
        }
        let fix = unused
            .whole
            .then(|| deletion_edit(source, unused.span.clone()))
            .flatten()
            .map(|edit| Fix {
                safety: FixSafety::Safe,
                edits: vec![edit],
            });
        findings.push(Finding {
            rule_id: crate::rule_id::RuleId::from_static(ID),
            finding_code: None,
            structured: None,
            message: message(&unused.dead_rules, unused.whole),
            span: unused.span,
            related: Vec::new(),
            frequency: None,
            confidence: None,
            fix,
        });
    }
}

fn message(dead_rules: &[String], whole: bool) -> String {
    if dead_rules.is_empty() {
        "This suppression directive matched no finding; remove it.".to_owned()
    } else if whole {
        format!(
            "This suppression of {} matched no finding; remove the directive.",
            dead_rules.join(", ")
        )
    } else {
        format!(
            "The suppressed {} matched no finding; remove {} from this directive.",
            if dead_rules.len() == 1 {
                "rule"
            } else {
                "rules"
            },
            dead_rules.join(", ")
        )
    }
}

/// A safe edit that removes a wholly dead directive comment: the full line when
/// the comment sits alone on it, otherwise the comment and one leading space.
/// Returns `None` for a comment spanning lines (container-prefixed or wrapped),
/// where a byte-range delete cannot stay clean; the finding then carries no fix.
fn deletion_edit(source: &str, span: Range<usize>) -> Option<Edit> {
    let text = source.get(span.clone())?;
    if text.contains('\n') || text.contains('\r') {
        return None;
    }
    let line_start = source[..span.start]
        .rfind(['\n', '\r'])
        .map_or(0, |index| index + 1);
    let line_end = source[span.end..]
        .find(['\n', '\r'])
        .map_or(source.len(), |index| span.end + index);
    let before = &source[line_start..span.start];
    let after = &source[span.end..line_end];
    if before.trim().is_empty() && after.trim().is_empty() {
        let rest = &source[line_end..];
        let break_len = if rest.starts_with("\r\n") {
            2
        } else {
            usize::from(rest.starts_with(['\n', '\r']))
        };
        Some(Edit {
            span: line_start..line_end + break_len,
            replacement: String::new(),
        })
    } else {
        let start = span.start - usize::from(before.ends_with(' '));
        Some(Edit {
            span: start..span.end,
            replacement: String::new(),
        })
    }
}
