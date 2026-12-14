//! TODO, FIXME, and HACK comments, read from the comments the source stage
//! extracted (ADR 0052), so strings and data values never match.
//!
//! A TODO starts at a comment line whose text begins with an uppercase marker,
//! optionally followed by a parenthesized tag: `TODO(owner/repo#1): text`. It
//! continues through the standalone comment lines directly below it, up to a
//! blank comment line or the next marker.
use std::{ops::Range, sync::LazyLock, time::SystemTime};

use omnicaliber_core::artifacts::text::SourceComment;
use regex::Regex;

static MARKER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:[-*]\s+)?(TODO|FIXME|HACK)(?:\(([^)]*)\))?(?:$|[:\s])")
        .unwrap_or_else(|error| panic!("invalid TODO marker pattern: {error}"))
});

/// One TODO comment.
#[derive(Debug)]
pub(crate) struct Todo<'a> {
    /// The text inside the parentheses after the marker, if any.
    pub(crate) tag: Option<&'a str>,
    /// The text after the marker and tag, with continuation lines joined by
    /// single spaces.
    pub(crate) text: String,
    /// The marker line in the original source, which findings anchor to.
    pub(crate) span: Range<usize>,
}

/// One comment line located in the source.
struct Line<'a> {
    text: &'a str,
    start: usize,
}

/// Every TODO in `comments`, in source order.
pub(crate) fn todos<'a>(source: &str, comments: &'a [SourceComment]) -> Vec<Todo<'a>> {
    let lines = lines(source, comments);
    let mut todos = Vec::new();
    let mut index = 0;
    while index < lines.len() {
        let line = &lines[index];
        index += 1;
        let Some(captures) = MARKER.captures(line.text) else {
            continue;
        };
        let head = captures.get(0).map_or(0, |whole| whole.end());
        let mut text = line.text[head..].trim().to_owned();
        let mut previous = line.start;
        while let Some(next) = lines.get(index) {
            if next.text.is_empty()
                || MARKER.is_match(next.text)
                || next.text.starts_with("omnicaliber-")
                || !standalone(source, next.start)
                || documentation(source, next.start)
                || source[previous..next.start].matches('\n').count() != 1
            {
                break;
            }
            if !text.is_empty() {
                text.push(' ');
            }
            text.push_str(next.text);
            previous = next.start;
            index += 1;
        }
        todos.push(Todo {
            tag: captures.get(2).map(|tag| tag.as_str().trim()),
            text,
            span: line.start..line.start + line.text.len(),
        });
    }
    todos
}

/// Split comments into trimmed lines with their source offsets. Code comments
/// already arrive one per line; a Markdown HTML comment may span several.
fn lines<'a>(source: &str, comments: &'a [SourceComment]) -> Vec<Line<'a>> {
    let mut lines = Vec::new();
    for comment in comments {
        let mut cursor = comment.start.min(source.len());
        for text in comment.text.lines().map(str::trim) {
            // Comment text is a verbatim slice of the source, so it is found at
            // or after the previous line.
            let start = if text.is_empty() {
                cursor
            } else {
                source
                    .get(cursor..)
                    .and_then(|rest| rest.find(text))
                    .map_or(cursor, |found| cursor + found)
            };
            lines.push(Line { text, start });
            cursor = start + text.len();
        }
    }
    lines
}

/// Whether only whitespace and comment delimiters precede `offset` on its line,
/// so a trailing comment after code never continues a TODO.
fn standalone(source: &str, offset: usize) -> bool {
    let start = source[..offset]
        .rfind('\n')
        .map_or(0, |newline| newline + 1);
    // A comment in a block quote follows the quote's markers.
    let before =
        source[start..offset].trim_start_matches(|ch: char| ch.is_whitespace() || ch == '>');
    // JSX and MDX wrap a comment in braces.
    before
        .strip_prefix("{/*")
        .unwrap_or(before)
        .chars()
        .all(|ch| ch.is_whitespace() || matches!(ch, '/' | '*' | '#' | '!' | '-' | '<'))
}

/// Whether the comment at `offset` is a doc comment (`///`, `//!`, `/**`),
/// which documents the next item rather than continuing a TODO.
fn documentation(source: &str, offset: usize) -> bool {
    let start = source[..offset]
        .rfind('\n')
        .map_or(0, |newline| newline + 1);
    let prefix = source[start..offset].trim();
    prefix.starts_with("///") || prefix.starts_with("//!") || prefix.starts_with("/**")
}

/// The items of a TODO tag, split on commas and whitespace:
/// `TODO(alice, acme/api#12, 2027-03-01)` has three.
pub(crate) fn tag_items(tag: Option<&str>) -> impl Iterator<Item = &str> {
    tag.into_iter()
        .flat_map(|tag| tag.split([',', ' ', '\t']))
        .map(str::trim)
        .filter(|item| !item.is_empty())
}

/// A calendar date as days since 1970-01-01.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Day(i64);

impl Day {
    /// Parse `YYYY-MM-DD`, rejecting dates that don't exist.
    pub(crate) fn parse(text: &str) -> Option<Self> {
        let bytes = text.as_bytes();
        if bytes.len() != 10
            || bytes[4] != b'-'
            || bytes[7] != b'-'
            || !text
                .bytes()
                .enumerate()
                .all(|(index, byte)| matches!(index, 4 | 7) || byte.is_ascii_digit())
        {
            return None;
        }
        let year: i64 = text[..4].parse().ok()?;
        let month: i64 = text[5..7].parse().ok()?;
        let day: i64 = text[8..].parse().ok()?;
        let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
        let length = match month {
            2 if leap => 29,
            2 => 28,
            4 | 6 | 9 | 11 => 30,
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            _ => return None,
        };
        (1..=length)
            .contains(&day)
            .then(|| Self(days_from_civil(year, month, day)))
    }

    /// The UTC calendar day containing `time`.
    pub(crate) fn of(time: SystemTime) -> Self {
        let seconds = match time.duration_since(SystemTime::UNIX_EPOCH) {
            Ok(after) => i64::try_from(after.as_secs()).unwrap_or(i64::MAX),
            Err(before) => -i64::try_from(before.duration().as_secs()).unwrap_or(i64::MAX),
        };
        Self(seconds.div_euclid(86_400))
    }

    /// The first day of the `days`-long window, counted from 1970-01-01,
    /// that contains this day.
    pub(crate) fn window_start(self, days: u32) -> Self {
        Self(self.0 - self.0.rem_euclid(i64::from(days.max(1))))
    }
}

impl std::fmt::Display for Day {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (year, month, day) = civil_from_days(self.0);
        write!(formatter, "{year:04}-{month:02}-{day:02}")
    }
}

// Howard Hinnant's proleptic Gregorian conversions.
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let day_of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let days = days + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted + 2) / 5 + 1;
    let month = if shifted < 10 {
        shifted + 3
    } else {
        shifted - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "fixtures are known to parse")]
mod tests {
    use super::*;
    use omnicaliber_core::execution::linked_source::source_facts;

    fn parse(path: &str, source: &str) -> Vec<(Option<String>, String, String)> {
        let facts = source_facts(path, source).unwrap().unwrap();
        todos(source, &facts.comments)
            .into_iter()
            .map(|todo| {
                (
                    todo.tag.map(str::to_owned),
                    todo.text,
                    source[todo.span].to_owned(),
                )
            })
            .collect()
    }

    #[test]
    fn todos_continue_in_block_quotes() {
        for (path, open, close) in [("a.md", "<!--", "-->"), ("a.mdx", "{/*", "*/}")] {
            let source = format!("> {open} TODO: remove after\n>    the fix {close}\n");
            let todos = parse(path, &source);
            assert_eq!(todos[0].1, "remove after the fix", "{path}");
        }
    }

    #[test]
    fn code_todos_join_standalone_continuation_lines() {
        let source = "// TODO(vitejs/vite#12345): drop this\n// workaround once fixed.\n//\n// unrelated\nlet s = \"TODO(a/b#1)\"; // FIXME https://github.com/a/b/issues/2: x\nfoo(); // trailing\n";
        let todos = parse("a.ts", source);
        assert_eq!(
            todos,
            [
                (
                    Some("vitejs/vite#12345".into()),
                    "drop this workaround once fixed.".into(),
                    "TODO(vitejs/vite#12345): drop this".into()
                ),
                (
                    None,
                    "https://github.com/a/b/issues/2: x".into(),
                    "FIXME https://github.com/a/b/issues/2: x".into()
                ),
            ]
        );
    }

    #[test]
    fn continuation_stops_at_directives_and_doc_comments() {
        let source = "// TODO: first\n// omnicaliber-disable-next-line omnicaliber/todo-date\n// TODO: second\n/// Docs for the next item, see https://github.com/a/b/issues/9.\nfn item() {}\n";
        assert_eq!(
            parse("a.rs", source)
                .into_iter()
                .map(|(_, text, _)| text)
                .collect::<Vec<_>>(),
            ["first", "second"]
        );
    }

    #[test]
    fn markdown_html_comments_and_strings() {
        let source = "# Notes\n\nTODO(a/b#1) in prose is not a comment.\n\n<!--\nHACK(2027-03-01): remove\nthe legacy endpoint.\n\nTODOS are not markers.\n-->\n\n```py\n# TODO(a/b#3)\n```\n";
        assert_eq!(
            parse("notes.md", source),
            [(
                Some("2027-03-01".into()),
                "remove the legacy endpoint.".into(),
                "HACK(2027-03-01): remove".into()
            )]
        );
        assert_eq!(
            parse("a.py", "x = '# TODO(a/b#1)'\n# todo: lowercase\n"),
            []
        );
        assert_eq!(parse("a.py", "# TODO\n")[0].1, "");
    }

    #[test]
    fn mdx_comments_and_exports() {
        let source = "{/* TODO(2027-03-01): remove */}\n{/* the notice. */}\n\n<Tab>\n  {/*\n    FIXME(a/b#2): rewrite\n    this tab.\n  */}\n</Tab>\n\nexport const a = 'TODO: text'\n// HACK(a/b#3): drop\n// this.\nexport const b = 1\n";
        let todos = parse("a.mdx", source);
        assert_eq!(
            todos
                .iter()
                .map(|(tag, text, _)| (tag.as_deref().unwrap(), text.as_str()))
                .collect::<Vec<_>>(),
            [
                ("2027-03-01", "remove the notice."),
                ("a/b#2", "rewrite this tab."),
                ("a/b#3", "drop this."),
            ]
        );
        assert_eq!(todos[0].2, "TODO(2027-03-01): remove");
    }

    #[test]
    fn days_round_trip_and_reject_impossible_dates() {
        for text in ["1970-01-01", "2000-02-29", "2027-03-01", "1969-12-31"] {
            assert_eq!(Day::parse(text).unwrap().to_string(), text);
        }
        for text in [
            "2027-02-29",
            "2027-13-01",
            "2027-00-10",
            "27-03-01",
            "2027-3-01",
        ] {
            assert!(Day::parse(text).is_none(), "{text}");
        }
        assert_eq!(
            Day::of(SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(86_399)),
            Day::parse("1970-01-01").unwrap()
        );
    }
}
