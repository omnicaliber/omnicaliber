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
use crate::execution::fix::{Edit, Fix, FixSafety};
use crate::rule_id::{KnownRules, RuleId};

pub(crate) const FORBIDDEN: &str = "omnicaliber/forbidden-suppression";

#[derive(Debug)]
struct Directive {
    line: usize,
    /// The delimited comment, or just the instruction for plain directives.
    span: Range<usize>,
    /// The directive word through the last rule ID, without the reason.
    words: Range<usize>,
    /// The last line of the comment, which a wrapped reason can move past `line`.
    last_line: usize,
    action: Action,
    rules: Vec<String>,
    has_reason: bool,
    /// Whether a blanket directive (empty `rules`) suppressed any finding.
    hit_any: AtomicBool,
    /// Per-named-rule suppression flags, parallel to `rules`.
    hit_rules: Vec<AtomicBool>,
}

impl Directive {
    fn next_line(&self) -> Option<usize> {
        matches!(self.action, Action::NextLine).then_some(self.last_line + 1)
    }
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
    /// The delimited comment or plain instruction that carries the directive.
    pub span: Range<usize>,
    /// Specific named rule ids that fired nothing; empty for a dead blanket directive.
    pub dead_rules: Vec<String>,
    /// Physical line after a next-line directive, even if blank.
    pub next_line: Option<usize>,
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

pub(crate) struct ForbiddenSuppression<'a> {
    pub rule: &'a str,
    pub words: Range<usize>,
    pub deletion: Option<Range<usize>>,
    pub unconfirmed: Vec<String>,
}

/// Parsed suppression directives. Code spans and code blocks never contain directives.
#[derive(Debug)]
pub struct Suppressions {
    directives: std::sync::Arc<[Directive]>,
    protected: BTreeSet<String>,
    /// Original source line for each line of an extracted comment body.
    lines: Vec<usize>,
    /// Every well-formed rule ID in a directive, and where it is in the source.
    named: Vec<(String, Range<usize>)>,
    /// The words of each reason in a directive that names no rule, and where
    /// they are in the source. They can be rule IDs written after the colon.
    reasons: Vec<Vec<(String, Range<usize>)>>,
    errors: Vec<DirectiveError>,
    /// The rule and source offset of every occurrence that [`Self::suppressed`] hid.
    hidden: Mutex<BTreeSet<(String, usize)>>,
}

impl Suppressions {
    pub(crate) fn has_directives(&self) -> bool {
        !self.directives.is_empty()
    }

    /// Read `omnicaliber-disable`, `enable`, `disable-line`, and
    /// `disable-next-line` comments, with optional whitespace-separated rule IDs
    /// and an optional reason after a colon.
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
        let mut reasons = Vec::new();
        let mut errors = Vec::new();
        let comments: Vec<_> = comments.into_iter().collect();
        for (index, comment) in comments.iter().enumerate() {
            // A rule ID can't contain a colon, so the first one starts the reason.
            let (instruction, reason) = comment
                .text
                .split_once(':')
                .unwrap_or((comment.text.as_str(), ""));
            let mut words = instruction.split_whitespace();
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
                _ => None,
            };
            if action.is_none() {
                let mut words = comment.text.split_whitespace();
                if let Some(word) = words.next()
                    && unknown_directive(word, words.next(), || {
                        stands_alone(document, &comments, index)
                    })
                {
                    errors.push(DirectiveError {
                        span: located.next(word),
                        message: format!(
                            "unknown suppression directive {word:?}, which has no effect; use omnicaliber-disable, omnicaliber-enable, omnicaliber-disable-line, or omnicaliber-disable-next-line"
                        ),
                    });
                }
            }
            if let Some(action) = action
                && let Some(position) = document.position(comment.start)
            {
                let mut instruction =
                    first.map_or(comment.start..comment.start, |word| located.next(word));
                let rules: Vec<String> = words.map(str::to_owned).collect();
                let (ids, mistakes) = locate_rules(&rules, &mut located);
                if let Some((_, last)) = ids.last() {
                    instruction.end = last.end;
                }
                let valid = mistakes.is_empty();
                named.extend(ids);
                errors.extend(mistakes);
                if !valid {
                    continue;
                }
                if rules.is_empty() {
                    let words = reason
                        .split([' ', '\t', '\r', '\n', ','])
                        .filter(|word| !word.is_empty())
                        .map(|word| (word.to_owned(), located.next(word)))
                        .collect::<Vec<_>>();
                    if !words.is_empty() {
                        reasons.push(words);
                    }
                }

                let hit_rules = rules.iter().map(|_| AtomicBool::new(false)).collect();
                let span = if delimited(source, comment.start) {
                    comment_span(source, comment.start)
                } else {
                    instruction.clone()
                };
                // Code, YAML, and TOML comments arrive one line at a time,
                // without delimiters.
                let last_line = delimited(source, comment.start)
                    .then(|| document.position(span.end.saturating_sub(1)))
                    .flatten()
                    .map_or(position.line, |end| end.line);
                directives.push(Directive {
                    line: position.line,
                    span,
                    words: instruction,
                    last_line,
                    action,
                    rules,
                    has_reason: !reason.trim().is_empty(),
                    hit_any: AtomicBool::new(false),
                    hit_rules,
                });
            }
        }
        Self {
            directives: directives.into(),
            protected: BTreeSet::new(),
            lines: Vec::new(),
            named,
            reasons,
            errors,
            hidden: Mutex::default(),
        }
    }

    /// Parse another source's directives under the same inline suppression policy.
    #[must_use]
    pub(crate) fn for_peer(&self, source: &str, comments: Vec<SourceComment>) -> Self {
        let mut peer = Self::from_comments(source, comments);
        peer.protected.clone_from(&self.protected);
        peer
    }

    pub(crate) fn for_rules(self, rules: &[crate::rules::Rule]) -> Self {
        self.protect(
            rules
                .iter()
                .filter(|rule| !rule.allow_inline_suppression)
                .map(crate::rules::Rule::id),
        )
    }

    pub(crate) fn protect<'a>(mut self, ids: impl Iterator<Item = &'a str>) -> Self {
        self.protected.extend(ids.map(str::to_owned));
        self
    }

    pub(crate) fn into_protected(self) -> BTreeSet<String> {
        self.protected
    }

    pub(crate) fn forbidden(&self) -> impl Iterator<Item = ForbiddenSuppression<'_>> {
        self.directives
            .iter()
            .filter(|directive| !matches!(directive.action, Action::Enable))
            .flat_map(move |directive| {
                self.protected
                    .iter()
                    .filter(move |id| directive.rules.is_empty() || directive.rules.contains(id))
                    .map(move |id| {
                        // Only the first named rule owns the edit, even when
                        // several stages report this directive.
                        let owner = directive.rules.first() == Some(id);
                        ForbiddenSuppression {
                            rule: id,
                            words: directive.words.clone(),
                            deletion: owner.then(|| directive.span.clone()),
                            unconfirmed: if owner {
                                directive
                                    .rules
                                    .iter()
                                    .filter(|name| !self.protected.contains(*name))
                                    .cloned()
                                    .collect()
                            } else {
                                Vec::new()
                            },
                        }
                    })
            })
    }

    /// Share directive hits with an embedded view. Only the file reports mistakes
    /// and unused directives. Fields already use file coordinates, so their line map is empty.
    pub(crate) fn for_embedded(&self, lines: Vec<usize>) -> Self {
        Self {
            directives: self.directives.clone(),
            protected: self.protected.clone(),
            lines,
            named: Vec::new(),
            reasons: Vec::new(),
            errors: Vec::new(),
            hidden: Mutex::default(),
        }
    }

    /// Mistakes in the comments, in source order. Any of them leaves evaluation
    /// incomplete: one in an `enable` can hide findings in the rest of the file.
    ///
    /// A directive with a malformed ID has no effect. One that names a rule
    /// `known` doesn't define still applies to the other rules it names.
    /// Without `known`, undefined rules and rules after the colon aren't
    /// reported.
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
        // Other linters put rule IDs after a colon. Here such a directive would
        // hide every rule's findings, with the IDs as its reason. A reason that
        // only mentions a rule, or starts with a path, is fine.
        if let Some(known) = known {
            for words in &self.reasons {
                if words
                    .iter()
                    .all(|(word, _)| known.defines(word) || known.first_party_name(word))
                {
                    let (word, span) = &words[0];
                    errors.push(DirectiveError {
                        span: span.clone(),
                        message: rule_after_colon(word),
                    });
                }
            }
        }
        errors.sort_by_key(|error| error.span.start);
        errors
    }

    /// The directives that hide findings and give no reason, in source order.
    /// Each span covers the directive and its rule IDs. An `enable` hides
    /// nothing, so it needs no reason.
    #[must_use]
    pub fn without_reason(&self) -> Vec<Range<usize>> {
        self.directives
            .iter()
            .filter(|directive| !directive.has_reason)
            .filter(|directive| !matches!(directive.action, Action::Enable))
            .map(|directive| directive.words.clone())
            .collect()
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
        if self.protected.contains(rule) {
            return false;
        }
        let Some(position) = document.position(offset) else {
            return false;
        };
        let line = self
            .lines
            .get(position.line - 1)
            .copied()
            .unwrap_or(position.line);
        let mut active_disable: Option<usize> = None;
        let mut line_hits: Vec<usize> = Vec::new();
        for (index, directive) in self.directives.iter().enumerate() {
            if directive.line > line {
                break;
            }
            let applies = (blanket && directive.rules.is_empty())
                || directive.rules.iter().any(|id| id == rule);
            match directive.action {
                Action::Line if applies && directive.line == line => line_hits.push(index),
                Action::NextLine if applies && directive.next_line() == Some(line) => {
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
        for directive in self.directives.iter() {
            match directive.action {
                // Enable directives re-enable; a redundant one is a separate
                // concern (RuboCop's RedundantCopEnableDirective), out of scope here.
                Action::Enable => continue,
                Action::Disable | Action::Line | Action::NextLine => {}
            }
            let next_line = directive.next_line();
            if directive.rules.is_empty() {
                if self.protected.is_empty() && !directive.hit_any.load(Ordering::Relaxed) {
                    result.push(UnusedSuppression {
                        span: directive.span.clone(),
                        dead_rules: Vec::new(),
                        next_line,
                        whole: true,
                    });
                }
                continue;
            }
            let mut dead = Vec::new();
            for (id, hit) in directive.rules.iter().zip(&directive.hit_rules) {
                if self.protected.contains(id) || !active.contains(id.as_str()) {
                    continue;
                }
                if !hit.load(Ordering::Relaxed) {
                    dead.push(id.clone());
                }
            }
            if dead.is_empty() {
                continue;
            }
            let whole = dead.len() == directive.rules.len();
            result.push(UnusedSuppression {
                span: directive.span.clone(),
                dead_rules: dead,
                next_line,
                whole,
            });
        }
        result
    }
}

/// Find a directive's rule IDs in the source, and the mistakes in them.
fn locate_rules(
    rules: &[String],
    located: &mut Words<'_>,
) -> (Vec<(String, Range<usize>)>, Vec<DirectiveError>) {
    let mut ids = Vec::new();
    let mut errors = Vec::new();
    for id in rules {
        let span = located.next(id);
        // Other linters start the reason with dashes. Report that once, and not
        // each word of the reason as a rule ID.
        if id.starts_with(['-', '–', '—']) {
            errors.push(DirectiveError {
                span,
                message: format!(
                    "invalid suppression directive: {id:?} doesn't start a reason; use a colon, as in \"omnicaliber-disable-line: the reason\""
                ),
            });
            break;
        }
        match RuleId::new(id) {
            Ok(_) => ids.push((id.clone(), span)),
            Err(error) => errors.push(DirectiveError {
                span,
                message: format!(
                    "invalid suppression directive: {error}; write a reason after a colon"
                ),
            }),
        }
    }
    (ids, errors)
}

fn rule_after_colon(name: &str) -> String {
    format!(
        "{name:?} is after the colon, so it's read as the reason and this directive hides every rule's findings; write rule IDs before the colon"
    )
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

/// Whether the comment at `start` has an opening delimiter in the source. Code
/// comments reach this type without theirs (see `comment_span`), so a `/*`
/// here starts an MDX comment.
fn delimited(source: &str, start: usize) -> bool {
    source
        .get(start..)
        .is_some_and(|rest| rest.starts_with("<!--") || rest.starts_with("/*"))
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

pub(crate) fn deletion_fix(source: &str, span: Range<usize>) -> Option<Fix> {
    deletion_edit(source, span).map(|edit| Fix {
        safety: FixSafety::Safe,
        edits: vec![edit],
    })
}

/// A safe edit that removes a directive comment: the full line when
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
