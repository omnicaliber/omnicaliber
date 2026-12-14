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
use std::collections::BTreeSet;
use std::ops::Range;
use std::sync::{
    Mutex, PoisonError,
    atomic::{AtomicBool, Ordering},
};

use crate::artifacts::text::{ProseArtifact, SourceComment, TextSource};
use crate::rule_id::{KnownRules, RuleId};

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

/// A mistake in a suppression comment, which keeps it from doing what it says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirectiveError {
    /// The word that is wrong.
    pub span: Range<usize>,
    /// What is wrong and how to correct it.
    pub message: String,
}

/// Parsed suppression directives. Code spans and code blocks never contain directives.
#[derive(Debug)]
pub struct Suppressions {
    directives: Vec<Directive>,
    /// Every well-formed rule ID in a directive, and where it is in the source.
    named: Vec<(String, Range<usize>)>,
    errors: Vec<DirectiveError>,
    /// The rule and source offset of every occurrence that [`Self::suppressed`] hid.
    hidden: Mutex<BTreeSet<(String, usize)>>,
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
        let mut named = Vec::new();
        let mut errors = Vec::new();
        let comments: Vec<_> = comments.into_iter().collect();
        for (index, comment) in comments.iter().enumerate() {
            let mut words = comment.text.split_whitespace();
            let first = words.next();
            let mut located = Words {
                source,
                offset: comment.start,
            };
            let action = match first {
                Some("omnicaliber-disable") => Some(Action::Disable),
                Some("omnicaliber-enable") => Some(Action::Enable),
                Some("omnicaliber-disable-line") => Some(Action::Line),
                Some("omnicaliber-disable-next-line") => Some(Action::NextLine),
                Some(word)
                    if unknown_directive(word, words.clone().next(), || {
                        stands_alone(document, &comments, index)
                    }) =>
                {
                    errors.push(DirectiveError {
                        span: located.next(word),
                        message: format!(
                            "unknown suppression directive {word:?}, which has no effect; use omnicaliber-disable, omnicaliber-enable, omnicaliber-disable-line, or omnicaliber-disable-next-line"
                        ),
                    });
                    None
                }
                _ => None,
            };
            if let Some(action) = action
                && let Some(position) = document.position(comment.start)
            {
                first.map(|word| located.next(word));
                let rules: Vec<String> = words.map(str::to_owned).collect();
                let mut valid = true;
                for id in &rules {
                    let span = located.next(id);
                    if let Err(error) = RuleId::new(id) {
                        errors.push(DirectiveError {
                            span,
                            message: format!("invalid suppression directive: {error}"),
                        });
                        valid = false;
                    } else {
                        named.push((id.clone(), span));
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
        Self {
            directives,
            named,
            errors,
            hidden: Mutex::default(),
        }
    }

    /// Mistakes in the comments, in source order. Any of them leaves evaluation
    /// incomplete: one in an `enable` can hide findings in the rest of the file.
    ///
    /// A directive with a malformed ID has no effect. One that names a rule
    /// `known` doesn't define still applies to the other rules it names.
    /// Without `known`, undefined rules aren't reported.
    #[must_use]
    pub fn errors(&self, known: Option<&KnownRules>) -> Vec<DirectiveError> {
        let mut errors = self.errors.clone();
        if let Some(known) = known {
            for (id, span) in self.named.iter().filter(|(id, _)| known.undefined(id)) {
                errors.push(DirectiveError {
                    span: span.clone(),
                    message: format!(
                        "unknown rule {id:?} in a suppression directive; no built-in rule or configured plugin defines it"
                    ),
                });
            }
        }
        errors.sort_by_key(|error| error.span.start);
        errors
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
        let suppressed = self.scan(document, rule, offset, true);
        if suppressed {
            self.hidden
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert((rule.to_owned(), offset));
        }
        suppressed
    }

    /// Every rule and source offset that [`Self::suppressed`] hid, so that a stage
    /// can tell another one which directives it used.
    pub(crate) fn hidden(&self) -> Vec<(String, usize)> {
        let hidden = self.hidden.lock().unwrap_or_else(PoisonError::into_inner);
        hidden.iter().cloned().collect()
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

/// Finds a comment's words in the source, in order.
struct Words<'a> {
    source: &'a str,
    offset: usize,
}

impl Words<'_> {
    /// The next occurrence of `word`, or the current position if a comment's
    /// text differs from its source.
    fn next(&mut self, word: &str) -> Range<usize> {
        let found = self.source.get(self.offset..).and_then(|s| s.find(word));
        let Some(found) = found else {
            return self.offset..self.offset;
        };
        let start = self.offset + found;
        self.offset = start + word.len();
        start..self.offset
    }
}

/// This project's packages whose names start with `omnicaliber-`, without that
/// prefix. Prose about one can start a comment.
const PACKAGES: &[&str] = &[
    "browser",
    "cli",
    "code-comments",
    "core",
    "dependency-cruiser",
    "docs",
    "javascript",
    "obsidian",
    "playground",
    "python",
    "syntax",
    "wasm-sandbox",
];

/// Whether a comment's first word is a directive that doesn't exist. `next` is
/// the word after it, and `alone` says whether the comment has no other text.
///
/// Prose can also start with such a word. So the word must be close to a
/// directive, stand alone, or come before a rule ID.
fn unknown_directive(word: &str, next: Option<&str>, alone: impl FnOnce() -> bool) -> bool {
    let word = word.to_ascii_lowercase();
    let Some(name) = word.strip_prefix("omnicaliber-") else {
        return false;
    };
    // `omnicaliber/sync` reads these comments and reports malformed ones.
    if name.starts_with("sync") || name.starts_with("label") || PACKAGES.contains(&name) {
        return false;
    }
    // English words, as in "omnicaliber-enabled repositories".
    let inflected = matches!(name, "enabled" | "enables" | "disabled" | "disables");
    let verb = name
        .split(|character: char| !character.is_ascii_lowercase())
        .next()
        .unwrap_or_default();
    if !inflected && (one_typo_apart(verb, "disable") || one_typo_apart(verb, "enable")) {
        return true;
    }
    !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte == b'-')
        && next.map_or_else(alone, |next| RuleId::new(next).is_ok())
}

/// Whether a comment is more than one line of a longer one. Code, YAML, and
/// TOML comments arrive one line at a time, so text on a neighboring line can
/// belong to the same sentence.
fn stands_alone(
    document: &(impl TextSource + ?Sized),
    comments: &[SourceComment],
    index: usize,
) -> bool {
    let comment = &comments[index];
    let delimited = [("<!--", "-->"), ("/*", "*/")].iter().any(|(open, close)| {
        document.source()[comment.start..]
            .strip_prefix(open)
            .and_then(|rest| rest.trim_start().strip_prefix(comment.text.trim()))
            .is_some_and(|rest| rest.trim_start().starts_with(close))
    });
    let line = |comment: &SourceComment| document.position(comment.start).map(|at| at.line);
    let neighbors = [index.checked_sub(1), Some(index + 1)];
    delimited
        || !neighbors
            .into_iter()
            .flatten()
            .filter_map(|index| comments.get(index))
            .filter(|neighbor| !neighbor.text.trim().is_empty())
            .any(|neighbor| match (line(comment), line(neighbor)) {
                (Some(line), Some(other)) => line.abs_diff(other) == 1,
                _ => false,
            })
}

/// Whether the words are equal or differ by one letter added, removed, replaced,
/// or swapped with its neighbor.
fn one_typo_apart(left: &str, right: &str) -> bool {
    let (left, right) = (left.as_bytes(), right.as_bytes());
    let same = left.iter().zip(right).take_while(|(a, b)| a == b).count();
    let (left, right) = (&left[same..], &right[same..]);
    match (left, right) {
        ([], []) => true,
        ([a, b, left @ ..], [c, d, right @ ..]) if a == d && b == c && left == right => true,
        ([_, rest @ ..], []) | ([], [_, rest @ ..]) => rest.is_empty(),
        ([_, left_rest @ ..], [_, right_rest @ ..]) => {
            left_rest == right_rest || left_rest == right || left == right_rest
        }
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
