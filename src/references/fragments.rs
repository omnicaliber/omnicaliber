//! Check link fragments against a file's headings, explicit anchors, and lines.
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    sync::{Arc, LazyLock, Mutex, OnceLock, PoisonError},
};

use pulldown_cmark::{CowStr, Event, Options, Parser, Tag, TagEnd};
use regex::Regex;
use serde::Deserialize;
use swc_html_ast::Token;

use super::{ArtifactRef, Scope};
use crate::artifacts::{html, markdown, prose::ProseError};

/// How headings become anchors. Markdown doesn't define this, so each site has
/// its own style.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HeadingAnchors {
    /// The style of GitHub's file view.
    Gfm,
}

/// The host's side of the inventory. The index asks for a file's content only
/// when a link names a fragment in it.
pub trait TargetSource: Send + Sync {
    /// Learn that a result depends on what is at a project-relative path, so a
    /// host can check again when that changes. The path might not exist, and it
    /// can lead through symlinks. It is never the project root.
    fn looked_up(&self, _project: &str, _path: &str) {}

    /// The file's UTF-8 source.
    ///
    /// # Errors
    /// Says why the content is unavailable. A link into the file is then an
    /// execution failure.
    fn read(&self, target: &ArtifactRef) -> Result<String, String>;
}

/// Whether a file has what a fragment names.
pub(super) enum Match {
    Found,
    /// Says what the file doesn't have.
    Missing(String),
}

/// What fragments can name in one file. Each part is computed at most once,
/// when a link first needs it.
#[derive(Default)]
pub(super) struct Facts {
    anchors: OnceLock<Result<Anchors, String>>,
    lines: OnceLock<Result<usize, String>>,
}

/// The document being checked, whose content can differ from the stored file.
pub(super) struct Current<'a> {
    pub(super) from: &'a ArtifactRef,
    pub(super) source: &'a str,
    pub(super) facts: Facts,
}

/// Facts per file, kept for the index's lifetime.
#[derive(Default)]
pub(super) struct Fragments {
    source: Option<Box<dyn TargetSource>>,
    cache: Mutex<BTreeMap<ArtifactRef, Arc<Facts>>>,
}

/// Other formats that GitHub renders instead of showing numbered lines.
const RENDERED: &[&str] = &[
    "adoc",
    "asc",
    "asciidoc",
    "creole",
    "csv",
    "geojson",
    "ipynb",
    "mdx",
    "mdown",
    "mdwn",
    "mediawiki",
    "mkd",
    "mkdn",
    "org",
    "pdf",
    "pod",
    "rdoc",
    "rst",
    "stl",
    "svg",
    "textile",
    "topojson",
    "tsv",
    "wiki",
];

/// Elements whose `id` and `name` GitHub keeps. Its sanitizer removes them from
/// the rest, as tested with its Markdown API on 2026-12-13.
const ANCHORED: &[&str] = &[
    "a",
    "b",
    "blockquote",
    "br",
    "code",
    "dd",
    "del",
    "details",
    "div",
    "dl",
    "dt",
    "em",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "hr",
    "i",
    "img",
    "ins",
    "kbd",
    "li",
    "mark",
    "ol",
    "p",
    "picture",
    "pre",
    "q",
    "rp",
    "rt",
    "ruby",
    "s",
    "samp",
    "section",
    "source",
    "span",
    "strike",
    "strong",
    "sub",
    "summary",
    "sup",
    "table",
    "tbody",
    "td",
    "tfoot",
    "th",
    "thead",
    "tr",
    "tt",
    "ul",
    "var",
];

const HEADINGS: &[&str] = &["h1", "h2", "h3", "h4", "h5", "h6"];

fn pattern(pattern: &str) -> Regex {
    Regex::new(pattern).unwrap_or_else(|error| panic!("invalid built-in pattern: {error}"))
}

/// `L10`, `L10-L20`, and the same with columns, such as `L10C5-L12C3`.
static LINES: LazyLock<Regex> = LazyLock::new(|| {
    pattern(r"^L(?P<start>[0-9]+)(?:C[0-9]+)?(?:-L(?P<end>[0-9]+)(?:C[0-9]+)?)?$")
});

/// What GitHub drops from a heading: everything but letters, marks, digits,
/// connectors, joiners, hyphens, and spaces.
static DROPPED: LazyLock<Regex> = LazyLock::new(|| pattern(r"[^\w\- ]"));

/// Tags that GFM shows as text. An HTML parser would read what follows them as
/// their content.
static SHOWN_TAG: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"(?i)<(/?(?:title|textarea|style|xmp|iframe|noembed|noframes|script|plaintext)(?:[\s/>]|$))",
    )
});

impl Fragments {
    pub(super) fn set_source(&mut self, source: Box<dyn TargetSource>) {
        self.source = Some(source);
    }

    /// Tell the host which path a result depends on.
    pub(super) fn looked_up(&self, project: &str, path: &str) {
        if let Some(source) = &self.source
            && !path.is_empty()
        {
            source.looked_up(project, path);
        }
    }

    /// Look up a decoded, nonempty `fragment` in `target`. `query` is the link's
    /// query. `current` is the target when the caller already holds its content.
    ///
    /// # Errors
    /// Says why the fragment can't be checked.
    pub(super) fn find(
        &self,
        scope: &Scope,
        target: &ArtifactRef,
        query: &str,
        fragment: &str,
        current: Option<&Current<'_>>,
    ) -> Result<Match, String> {
        if fragment.contains(":~:") {
            return Err("text fragments aren't checked".into());
        }
        let extension = target
            .path
            .rsplit_once('.')
            .map_or(String::new(), |(_, extension)| extension.to_lowercase());
        let plain = query.split('&').any(|parameter| parameter == "plain=1");
        let place = format!("{}:{}", target.project, target.path);
        let cached;
        let facts = if let Some(current) = current {
            &current.facts
        } else {
            cached = self.facts(target);
            &cached
        };
        if !plain && matches!(extension.as_str(), "md" | "markdown") {
            let Some(HeadingAnchors::Gfm) = scope.heading_anchors else {
                return Err(format!(
                    "fragment {fragment:?} can't be checked: project {:?} doesn't set heading_anchors",
                    scope.name
                ));
            };
            let anchors = facts
                .anchors
                .get_or_init(|| self.read(target, current, anchors))
                .as_ref()
                .map_err(Clone::clone)?;
            if anchors.contain(fragment, &target.path) {
                return Ok(Match::Found);
            }
            let lower = fragment.to_lowercase();
            let unprefixed = lower.strip_prefix("user-content-").unwrap_or(&lower);
            if anchors.footnotes
                && ["fn-", "fnref-"]
                    .iter()
                    .any(|start| unprefixed.starts_with(start))
            {
                return Err(format!(
                    "footnote fragment {fragment:?} can't be checked, because GitHub's footnote anchors vary"
                ));
            }
            let hint = if scope.line_links && LINES.is_match(fragment) {
                "; add ?plain=1 before the fragment to link to a line"
            } else {
                ""
            };
            return Ok(Match::Missing(format!(
                "{place} has no heading or anchor {fragment:?}{hint}"
            )));
        }
        let Some(range) = LINES.captures(fragment) else {
            return Err(format!(
                "{place} isn't rendered Markdown, so fragment {fragment:?} can't be checked"
            ));
        };
        if !scope.line_links {
            return Err(format!(
                "line fragment {fragment:?} can't be checked: project {:?} doesn't set line_links",
                scope.name
            ));
        }
        if !plain && RENDERED.contains(&extension.as_str()) {
            return Err(format!(
                "GitHub renders {place}, so line fragment {fragment:?} can't be checked"
            ));
        }
        let count = facts
            .lines
            .get_or_init(|| self.read(target, current, |source| Ok(source.lines().count())))
            .clone()?;
        let exists = ["start", "end"]
            .into_iter()
            .filter_map(|name| range.name(name))
            // A number too large to parse is past the end of any file.
            .all(|line| {
                line.as_str()
                    .parse::<usize>()
                    .is_ok_and(|line| (1..=count).contains(&line))
            });
        Ok(if exists {
            Match::Found
        } else {
            Match::Missing(format!(
                "{place} has no {fragment}; its last line is {count}"
            ))
        })
    }

    /// The target's entry. Work on its content happens outside this lock, so
    /// links to different files don't wait for each other.
    fn facts(&self, target: &ArtifactRef) -> Arc<Facts> {
        let mut cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
        Arc::clone(cache.entry(target.clone()).or_default())
    }

    fn read<T>(
        &self,
        target: &ArtifactRef,
        current: Option<&Current<'_>>,
        extract: impl FnOnce(&str) -> Result<T, String>,
    ) -> Result<T, String> {
        if let Some(current) = current {
            return extract(current.source);
        }
        self.source
            .as_ref()
            .ok_or_else(|| "the host supplies no content for link targets".to_owned())
            .and_then(|source| source.read(target))
            .and_then(|source| extract(&source))
            .map_err(|error| format!("can't read {}:{}: {error}", target.project, target.path))
    }
}

/// Anchors of one rendered Markdown file.
#[derive(Default)]
struct Anchors {
    names: BTreeSet<String>,
    /// Whether the file refers to a footnote, which adds anchors that aren't in
    /// `names`.
    footnotes: bool,
}

impl Anchors {
    /// Whether GitHub scrolls to `fragment`. It ignores the fragment's case and
    /// accepts the `user-content-` prefix that its page adds to every anchor.
    fn contain(&self, fragment: &str, path: &str) -> bool {
        let lower = fragment.to_lowercase();
        // Browsers define `#top`. GitHub adds `#readme` where it shows a README
        // below a file list.
        if lower == "top" {
            return true;
        }
        let name = path.rsplit('/').next().unwrap_or(path).to_lowercase();
        if lower == "readme" && name.starts_with("readme.") {
            return true;
        }
        [fragment, &lower]
            .into_iter()
            .flat_map(|name| [Some(name), name.strip_prefix("user-content-")])
            .flatten()
            .any(|name| self.names.contains(name))
    }
}

/// Anchors of a Markdown file as GitHub renders it: one per heading, including
/// raw HTML headings, and the explicit `id` and `name` values that it keeps.
fn anchors(source: &str) -> Result<Anchors, String> {
    let body = markdown::front_matter::body_start(source)
        .map_err(|error| format!("invalid front matter: {error}"))?;
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_FOOTNOTES;
    let mut footnotes: HashMap<CowStr<'_>, usize> = HashMap::new();
    let events = Parser::new_ext(&source[body..], options).filter_map(|event| match event {
        // A heading's anchor includes the number that GitHub gives a footnote.
        Event::FootnoteReference(label) => {
            let next = footnotes.len() + 1;
            let number = *footnotes.entry(label).or_insert(next);
            Some(Event::Text(number.to_string().into()))
        }
        // The writer would add its own anchor.
        Event::Start(Tag::FootnoteDefinition(_)) | Event::End(TagEnd::FootnoteDefinition) => None,
        Event::Html(html) => Some(Event::Html(as_shown(&html).into())),
        Event::InlineHtml(html) => Some(Event::InlineHtml(as_shown(&html).into())),
        event => Some(event),
    });
    let mut rendered = String::new();
    pulldown_cmark::html::push_html(&mut rendered, events);
    let names = names(&rendered).map_err(|error| error.to_string())?;
    Ok(Anchors {
        names,
        footnotes: !footnotes.is_empty(),
    })
}

/// Raw HTML with the tags that GitHub shows as text.
fn as_shown(html: &str) -> String {
    SHOWN_TAG.replace_all(html, "&lt;$1").into_owned()
}

/// Heading anchors and explicit anchors in HTML. A heading ends at the next
/// heading tag.
fn names(html: &str) -> Result<BTreeSet<String>, ProseError> {
    let mut names = BTreeSet::new();
    let mut slugs = Slugs::default();
    let mut heading: Option<String> = None;
    for token in html::tokens(html)? {
        match token {
            Token::Character { value, .. } => {
                if let Some(text) = &mut heading {
                    text.push(value);
                }
            }
            Token::StartTag {
                tag_name,
                attributes,
                ..
            } => {
                if HEADINGS.contains(&&*tag_name) {
                    names.extend(heading.replace(String::new()).map(|text| slugs.next(&text)));
                }
                if ANCHORED.contains(&&*tag_name) {
                    for name in ["id", "name"] {
                        // Browsers keep the first of repeated attributes.
                        let attribute = attributes.iter().find(|found| &*found.name == name);
                        names.extend(
                            attribute
                                .and_then(|found| found.value.as_ref())
                                .map(ToString::to_string),
                        );
                    }
                }
            }
            Token::EndTag { tag_name, .. } if HEADINGS.contains(&&*tag_name) => {
                names.extend(heading.take().map(|text| slugs.next(&text)));
            }
            _ => {}
        }
    }
    names.extend(heading.map(|text| slugs.next(&text)));
    Ok(names)
}

/// Heading anchors used so far in one file, with the last suffix given to each.
#[derive(Default)]
struct Slugs(HashMap<String, usize>);

impl Slugs {
    /// The anchor of the next heading. A repeated one gets the first free
    /// number, so it never matches a heading that already ends with that number.
    fn next(&mut self, heading: &str) -> String {
        // Lowercase each character by itself, because `str::to_lowercase` changes
        // a final sigma and GitHub doesn't.
        let lower: String = heading.chars().flat_map(char::to_lowercase).collect();
        let base = DROPPED.replace_all(&lower, "").replace(' ', "-");
        let mut slug = base.clone();
        while self.0.contains_key(&slug) {
            let suffix = self.0.entry(base.clone()).or_default();
            *suffix += 1;
            slug = format!("{base}-{suffix}");
        }
        self.0.insert(slug.clone(), 0);
        slug
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "test fixtures")]
    use super::anchors;

    fn assert_anchors(source: &str, expected: &[&str]) {
        let found = anchors(source).unwrap().names;
        for anchor in expected {
            assert!(found.contains(*anchor), "{anchor:?} not in {found:?}");
        }
        assert_eq!(found.len(), expected.len(), "{found:?}");
    }

    // Expected anchors are what GitHub's Markdown API returned on 2026-12-13.
    #[test]
    fn headings_have_the_anchors_that_github_gives_them() {
        for (source, expected) in [
            (
                "# What's new? (v2.0) & more: a/b_c — d – e",
                "whats-new-v20--more-ab_c--d--e",
            ),
            (
                "# Café Ünïcode ÀÉ 日本語 İstanbul ΑΣ",
                "café-ünïcode-àé-日本語-i\u{307}stanbul-ασ",
            ),
            (
                "# `code span` and *emph* and [link](http://x.com) ~~gone~~ snake_case __bold__",
                "code-span-and-emph-and-link-gone-snake_case-bold",
            ),
            ("# :rocket: Launch", "rocket-launch"),
            ("# 🚀 Launch emoji", "-launch-emoji"),
            ("# ⚙\u{fe0f} Gear", "\u{fe0f}-gear"),
            ("# 👨\u{200d}👩\u{200d}👧 Family", "\u{200d}\u{200d}-family"),
            ("# Image ![alt text](x.png) here", "image--here"),
            ("# A <b>bold</b> &amp; &lt;T&gt; `<T>`", "a-bold--t-t"),
            (
                "#   Trailing  double  spaces ##",
                "trailing--double--spaces",
            ),
            ("# ½ ² ① Ⅷ a·b ‿x ª", "---ⅷ-ab-‿x-ª"),
            ("# A&nbsp;b", "ab"),
            ("# a<!-- c -->b", "ab"),
            ("Setext\nheading\n=======", "setextheading"),
            (
                "<h2 align=\"center\">Raw <em>HTML</em> Heading</h2>",
                "raw-html-heading",
            ),
            (
                "<h1 align=\"center\">\n  <img src=\"a.png\" alt=\"logo\">\n  <br>\n  My Title\n</h1>",
                "------my-title",
            ),
            ("> # Quoted heading", "quoted-heading"),
            ("- # Item heading", "item-heading"),
            (
                "# Foo [^n] and [^m] and [^n]\n\n[^n]: one\n[^m]: two",
                "foo-1-and-2-and-1",
            ),
            ("---\ntitle: Front matter\n---\n\n# Body", "body"),
            ("---\n\n# After a rule", "after-a-rule"),
            ("\u{feff}# First", "first"),
            ("\u{feff}---\na: b\n---\n# First", "first"),
            ("Set the page <title> here.\n\n## After", "after"),
            ("<iframe\n src=\"x\">\n\n## After", "after"),
            ("# The <title> tag", "the-title-tag"),
            ("# The <object> tag", "the--tag"),
            ("<template>\n\n# Inside\n\n</template>", "inside"),
        ] {
            assert_anchors(source, &[expected]);
        }
    }

    #[test]
    fn repeated_headings_skip_numbers_that_are_taken() {
        assert_anchors(
            "# Setup\n## Setup\n## Setup 1\n## Setup",
            &["setup", "setup-1", "setup-1-1", "setup-2"],
        );
    }

    #[test]
    fn explicit_anchors_count_only_where_they_render() {
        assert_anchors(
            "<a name=\"named\"></a> <a id=\"x\">y</a>\n\n<div id=\"block\">d</div>\n\n\
             <h2 id=\"custom\">With id</h2>\n\n<!-- <a id=\"comment\"></a> -->\n\n\
             `<a id=\"code\">`\n\n```html\n<a id=\"fence\"></a>\n# Fenced\n```\n",
            &["named", "x", "block", "custom", "with-id"],
        );
    }

    #[test]
    fn anchors_that_github_removes_do_not_count() {
        assert_anchors(
            "<button id=\"b\">x</button> <x-y id=\"c\">x</x-y>\n\n<form name=\"f\"></form>",
            &[],
        );
    }

    #[test]
    fn nesting_has_no_limit() {
        for nested in [
            "<div>",
            "<div></foo>",
            "<div><svg><a>",
            "<table><tr><td>",
            "Pass <file> here.\n\n",
        ] {
            let source = format!("{}\n\n# Deep", nested.repeat(20_000));
            assert!(anchors(&source).unwrap().names.contains("deep"), "{nested}");
        }
    }

    #[test]
    fn invalid_front_matter_is_an_error() {
        assert!(anchors("---\na: [\n---\n\n# Body").is_err());
    }
}
