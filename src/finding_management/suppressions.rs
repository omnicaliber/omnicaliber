//! Parsed comment directives for selectively suppressing rule occurrences.
//!
//! The struct also books the inverse question the `omnicaliber/unused-suppression` rule
//! reports: which directives suppressed nothing. Following `ESLint`'s
//! `usedDisableDirectives` set and Ruff's per-directive `matches`, each
//! directive records, as it fires, which rule it suppressed (a blanket directive
//! records only that it suppressed *something*; a scoped one records per named
//! rule). A directive that never fires is dead. Usage is interior-mutable so the
//! one-way `suppressed()` query keeps its `&self` signature while a single shared
//! instance accumulates hits across every evaluator in a document run. The hit
//! flags use `Relaxed` ordering because that one instance is threaded
//! *sequentially* through a document's evaluators, never shared across threads
//! mid-run; concurrent marking of the same instance would need stronger ordering.
use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::artifacts::text::{ProseArtifact, SourceComment, TextSource};

#[derive(Debug)]
struct Directive {
    line: usize,
    /// Full source span of the comment carrying the directive, for the finding
    /// and the delete fix.
    span: Range<usize>,
    action: Action,
    rules: Vec<String>,
    /// Whether a blanket directive (empty `rules`) suppressed any finding.
    hit_any: AtomicBool,
    /// Per-named-rule suppression flags, parallel to `rules`.
    hit_rules: Vec<AtomicBool>,
}

#[derive(Debug)]
enum Action {
    Disable,
    Enable,
    Line,
    NextLine,
}

/// A directive that suppressed nothing on this run, reported by `omnicaliber/unused-suppression`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnusedSuppression {
    /// Full source span of the comment carrying the directive.
    pub span: Range<usize>,
    /// Specific named rule ids that fired nothing; empty for a dead blanket directive.
    pub dead_rules: Vec<String>,
    /// Whether every rule the directive covers is dead, so the whole comment can go.
    pub whole: bool,
}

/// Parsed suppression directives. Code spans and code blocks never contain directives.
#[derive(Debug)]
pub struct Suppressions {
    directives: Vec<Directive>,
    errors: Vec<String>,
}

impl Suppressions {
    /// Read `omnicaliber-disable`, `enable`, `disable-line`, and
    /// `disable-next-line` comments, with optional whitespace-separated rule IDs.
    #[must_use]
    pub fn new(document: &(impl ProseArtifact + ?Sized)) -> Self {
        Self::from_comments(document, document.comments())
    }

    /// Read directives from an adapter-selected comment scope in source order.
    #[must_use]
    pub fn from_comments(
        document: &(impl TextSource + ?Sized),
        comments: impl IntoIterator<Item = SourceComment>,
    ) -> Self {
        let source = document.source();
        let mut directives = Vec::new();
        let mut errors = Vec::new();
        for comment in comments {
            let mut words = comment.text.split_whitespace();
            let action = match words.next() {
                Some("omnicaliber-disable") => Some(Action::Disable),
                Some("omnicaliber-enable") => Some(Action::Enable),
                Some("omnicaliber-disable-line") => Some(Action::Line),
                Some("omnicaliber-disable-next-line") => Some(Action::NextLine),
                _ => None,
            };
            if let Some(action) = action
                && let Some(position) = document.position(comment.start)
            {
                let rules: Vec<String> = words.map(str::to_owned).collect();
                let mut valid = true;
                for id in &rules {
                    if let Err(error) = crate::rule_id::RuleId::new(id) {
                        errors.push(format!(
                            "invalid suppression directive at byte {}: {error}",
                            comment.start
                        ));
                        valid = false;
                    }
                }
                if !valid {
                    continue;
                }

                let hit_rules = rules.iter().map(|_| AtomicBool::new(false)).collect();
                directives.push(Directive {
                    line: position.line,
                    span: comment_span(source, comment.start),
                    action,
                    rules,
                    hit_any: AtomicBool::new(false),
                    hit_rules,
                });
            }
        }
        Self { directives, errors }
    }

    /// Invalid directive identities with their original source offsets.
    /// These directives never suppress findings and leave evaluation incomplete.
    #[must_use]
    pub fn errors(&self) -> &[String] {
        &self.errors
    }

    /// Whether a rule occurrence starting at this source offset is suppressed.
    /// Block directives take effect on their comment's line, in source order.
    /// Records the deciding directive as used, so `unused()` can report the rest.
    #[must_use]
    pub fn suppressed(
        &self,
        document: &(impl TextSource + ?Sized),
        rule: &str,
        offset: usize,
    ) -> bool {
        self.scan(document, rule, offset, true)
    }

    /// Whether a directive that *explicitly names* `rule` suppresses `offset`,
    /// ignoring blanket directives. The `omnicaliber/unused-suppression` report uses this so
    /// a project can silence it with an explicit directive, while a blanket
    /// `disable` never hides the very dead directive it would otherwise report.
    #[must_use]
    pub fn suppressed_explicitly(
        &self,
        document: &(impl TextSource + ?Sized),
        rule: &str,
        offset: usize,
    ) -> bool {
        self.scan(document, rule, offset, false)
    }

    /// Whether a rule-less directive suppresses `offset`. A caller that names
    /// no rule still honours blanket `disable` regions and line directives.
    #[must_use]
    pub fn suppressed_by_blanket(
        &self,
        document: &(impl TextSource + ?Sized),
        offset: usize,
    ) -> bool {
        // Rule IDs are never empty, so no named directive matches.
        self.scan(document, "", offset, true)
    }

    /// Resolve suppression at `offset`, recording the deciding directives as used.
    /// Mirrors `ESLint` marking only the directive that actually suppressed the
    /// problem (`disableDirectivesForProblem.at(-1)`): the region's currently
    /// active disable, plus any same-line line directive. `blanket` admits
    /// rule-less directives; the omnicaliber/unused-suppression report sets it false.
    fn scan(
        &self,
        document: &(impl TextSource + ?Sized),
        rule: &str,
        offset: usize,
        blanket: bool,
    ) -> bool {
        let Some(position) = document.position(offset) else {
            return false;
        };
        let mut active_disable: Option<usize> = None;
        let mut line_hits: Vec<usize> = Vec::new();
        for (index, directive) in self.directives.iter().enumerate() {
            if directive.line > position.line {
                break;
            }
            let applies = (blanket && directive.rules.is_empty())
                || directive.rules.iter().any(|id| id == rule);
            match directive.action {
                Action::Line if applies && directive.line == position.line => line_hits.push(index),
                Action::NextLine if applies && directive.line + 1 == position.line => {
                    line_hits.push(index);
                }
                Action::Disable if applies => active_disable = Some(index),
                Action::Enable if applies => active_disable = None,
                _ => {}
            }
        }
        let suppressed = !line_hits.is_empty() || active_disable.is_some();
        if suppressed {
            for index in line_hits {
                self.mark(index, rule);
            }
            if let Some(index) = active_disable {
                self.mark(index, rule);
            }
        }
        suppressed
    }

    /// Record that the directive at `index` suppressed `rule`.
    fn mark(&self, index: usize, rule: &str) {
        let directive = &self.directives[index];
        if directive.rules.is_empty() {
            directive.hit_any.store(true, Ordering::Relaxed);
        } else if let Some(position) = directive.rules.iter().position(|id| id == rule) {
            directive.hit_rules[position].store(true, Ordering::Relaxed);
        }
    }

    /// Directives that suppressed nothing, judged only against rules that ran.
    ///
    /// `active` is the set of rule ids actually evaluated this pass. A named rule
    /// not in `active` is left unjudged: it never ran, so its directive is neither
    /// used nor provably dead (Hu et al.'s caveat that "unused" is not "was always
    /// wrong"). With no rules to judge against, nothing is reported.
    #[must_use]
    pub fn unused(&self, active: &std::collections::HashSet<&str>) -> Vec<UnusedSuppression> {
        let mut result = Vec::new();
        if active.is_empty() {
            return result;
        }
        for directive in &self.directives {
            match directive.action {
                // Enable directives re-enable; a redundant one is a separate
                // concern (RuboCop's RedundantCopEnableDirective), out of scope here.
                Action::Enable => continue,
                Action::Disable | Action::Line | Action::NextLine => {}
            }
            if directive.rules.is_empty() {
                if !directive.hit_any.load(Ordering::Relaxed) {
                    result.push(UnusedSuppression {
                        span: directive.span.clone(),
                        dead_rules: Vec::new(),
                        whole: true,
                    });
                }
                continue;
            }
            // Count only this directive's rules that actually ran; a rule absent
            // from the run is left unjudged (neither used nor reported dead).
            let mut judged = 0usize;
            let mut dead = Vec::new();
            for (id, hit) in directive.rules.iter().zip(&directive.hit_rules) {
                if !active.contains(id.as_str()) {
                    continue;
                }
                judged += 1;
                if !hit.load(Ordering::Relaxed) {
                    dead.push(id.clone());
                }
            }
            if judged == 0 || dead.is_empty() {
                continue;
            }
            // Whole only when every rule the directive names is dead, so an
            // unjudged (not-run) rule keeps the directive partial and fix-less.
            let whole = dead.len() == directive.rules.len();
            result.push(UnusedSuppression {
                span: directive.span.clone(),
                dead_rules: dead,
                whole,
            });
        }
        result
    }
}

/// Full source span of the comment opening at `start`, through its closing
/// delimiter. An MDX comment that is alone in its braces includes them, because
/// the braces are part of how MDX spells a comment. Only MDX documents hold
/// directives that start with `/*`: code comments are checked as separate text,
/// without their delimiters.
fn comment_span(source: &str, start: usize) -> Range<usize> {
    let code = source[start..].starts_with("/*");
    let closing = if code { "*/" } else { "-->" };
    let end = source[start..]
        .find(closing)
        .map_or(source.len(), |offset| start + offset + closing.len());
    if code
        && let Some(before) = source[..start].trim_end().strip_suffix('{')
        && let Some(after) = source[end..].trim_start().strip_prefix('}')
    {
        return before.len()..source.len() - after.len();
    }
    start..end
}
