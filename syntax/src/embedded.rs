//! JavaScript that another format embeds, such as the expressions in MDX.
use tree_sitter::{Node, Tree};

use crate::{Language, comments::is_comment};

/// Where a fragment of JavaScript sits in its host format.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Embedded {
    /// Top-level `import` and `export` statements.
    Module,
    /// A braced expression. It may be empty or hold only comments.
    Expression,
    /// A braced attribute value, which must hold an expression.
    Value,
    /// A braced attribute spread, such as `...props`.
    Spread,
}

/// Whether `source` is one complete fragment of this kind. A host uses this to
/// find where the fragment ends, because a brace can sit in a string or comment.
///
/// The grammar accepts some code that a JavaScript engine rejects, so this
/// doesn't prove that the code is valid.
#[must_use]
pub fn is_complete_javascript(source: &str, kind: Embedded) -> bool {
    match kind {
        Embedded::Module => parse(source).is_some_and(|tree| {
            code(tree.root_node())
                .iter()
                .all(|node| matches!(node.kind(), "import_statement" | "export_statement"))
        }),
        Embedded::Expression if javascript_trivia_only(source) => true,
        Embedded::Expression | Embedded::Value => wrapped(source, "(", ")", |node| {
            node.kind() == "parenthesized_expression" && code(node).len() == 1
        }),
        Embedded::Spread => wrapped(source, "({", "})", |node| {
            code(node)
                .first()
                .filter(|object| object.kind() == "object")
                .is_some_and(
                    |object| matches!(code(*object)[..], [only] if only.kind() == "spread_element"),
                )
        }),
    }
}

/// Wrap a fragment so that it parses on its own.
fn standalone(source: &str, kind: Embedded) -> String {
    match kind {
        Embedded::Module => source.to_owned(),
        Embedded::Spread => format!("({{\n{source}\n}})"),
        Embedded::Expression | Embedded::Value => format!("(\n{source}\n)"),
    }
}

/// Whether this code holds a JSX element or fragment.
#[must_use]
pub fn holds_jsx(source: &str, kind: Embedded) -> bool {
    let Some(tree) = parse(&standalone(source, kind)) else {
        return false;
    };
    let mut pending = vec![tree.root_node()];
    while let Some(node) = pending.pop() {
        if node.kind().starts_with("jsx_") {
            return true;
        }
        let mut cursor = node.walk();
        pending.extend(node.named_children(&mut cursor));
    }
    false
}

/// Whether a reader may see words from this code: JSX with words between its
/// tags, or an expression that is only a string or template with words.
#[must_use]
pub fn holds_text(source: &str, kind: Embedded) -> bool {
    let source = standalone(source, kind);
    let Some(tree) = parse(&source) else {
        return false;
    };
    let words = |node: Node<'_>| source[node.byte_range()].contains(|c: char| c.is_alphabetic());
    let shown = |node: Node<'_>| {
        let mut cursor = node.walk();
        matches!(node.kind(), "string" | "template_string")
            && node
                .named_children(&mut cursor)
                .any(|part| part.kind() == "string_fragment" && words(part))
    };
    let mut pending = vec![tree.root_node()];
    while let Some(node) = pending.pop() {
        if (node.kind() == "jsx_text" && words(node))
            || (kind == Embedded::Expression
                && node.kind() == "parenthesized_expression"
                && node.start_byte() == 0
                && code(node).into_iter().any(shown))
        {
            return true;
        }
        let mut cursor = node.walk();
        pending.extend(node.named_children(&mut cursor));
    }
    false
}

/// Whether a blank line separates two top-level statements, so that the source
/// was already complete at that line.
#[must_use]
pub fn has_separate_statements(source: &str) -> bool {
    parse(source).is_some_and(|tree| {
        let mut cursor = tree.root_node().walk();
        let nodes: Vec<_> = tree.root_node().named_children(&mut cursor).collect();
        nodes.windows(2).any(|pair| {
            source[pair[0].end_byte()..pair[1].start_byte()]
                .matches('\n')
                .count()
                > 1
        })
    })
}

/// What counting brackets says about where a fragment ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Brackets {
    /// A bracket or string is still open.
    Open,
    /// More brackets open than close, but some may be plain characters.
    MaybeOpen,
    /// Only the grammar can tell whether the fragment is complete.
    Closed,
}

/// Counts brackets in text that grows, reading each byte once. A host that asks
/// again after each `}` would otherwise parse a long fragment many times.
///
/// JSX text, regular expressions, comments, and templates can hold unmatched
/// brackets and quotes, so the count is a guess after any `<`, `/`, or backtick
/// outside a string.
#[derive(Debug, Default)]
pub struct BracketCounter {
    read: String,
    depth: isize,
    quote: Option<u8>,
    escaped: bool,
    guess: bool,
}

impl BracketCounter {
    /// Count the brackets in `source`, continuing if it extends the last one.
    pub fn count(&mut self, source: &str) -> Brackets {
        if !source.starts_with(&self.read) {
            *self = Self::default();
        }
        let start = self.read.len();
        for byte in source[start..].bytes() {
            self.add(byte);
        }
        self.read.push_str(&source[start..]);
        match (self.quote.is_some() || self.depth > 0, self.guess) {
            (true, false) => Brackets::Open,
            (true, true) => Brackets::MaybeOpen,
            (false, _) => Brackets::Closed,
        }
    }

    fn add(&mut self, byte: u8) {
        if let Some(quote) = self.quote {
            if self.escaped {
                self.escaped = false;
            } else if byte == b'\\' {
                self.escaped = true;
            } else if byte == quote {
                self.quote = None;
            } else if matches!(byte, b'\n' | b'\r') {
                self.quote = None;
                self.guess = true;
            }
            return;
        }
        match byte {
            b'{' | b'[' | b'(' => self.depth += 1,
            b'}' | b']' | b')' => self.depth -= 1,
            b'"' | b'\'' if !self.guess => self.quote = Some(byte),
            b'<' | b'/' | b'`' => self.guess = true,
            _ => {}
        }
    }
}

/// The syntax tree, or `None` when the source has a syntax error.
///
/// The grammar rejects a bare `&` in JSX text and attributes, such as in a URL
/// with two query parameters. JSX allows it. Reading `|` instead avoids that:
/// JavaScript accepts `|` wherever it accepts `&`, and offsets stay the same.
fn parse(source: &str) -> Option<Tree> {
    let source = source.replace('&', "|");
    let tree = Language::JavaScript.parse(source.as_bytes()).ok()?;
    (!tree.root_node().has_error()).then_some(tree)
}

fn code(node: Node<'_>) -> Vec<Node<'_>> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor)
        .filter(|child| !is_comment(*child))
        .collect()
}

/// Whether a JavaScript fragment contains only whitespace and comments.
#[must_use]
pub fn javascript_trivia_only(source: &str) -> bool {
    let start = source.trim_start();
    start.is_empty()
        || (start.starts_with('/')
            && parse(source).is_some_and(|tree| code(tree.root_node()).is_empty()))
}

/// Parse the source between delimiters, and check the one expression that they
/// must form. This rejects `a) + (b`, which only looks balanced when wrapped.
fn wrapped(source: &str, open: &str, close: &str, check: impl Fn(Node<'_>) -> bool) -> bool {
    let wrapped = format!("{open}\n{source}\n{close}");
    parse(&wrapped).is_some_and(|tree| {
        let statements = code(tree.root_node());
        let [statement] = statements[..] else {
            return false;
        };
        matches!(
            code(statement)[..],
            [expression] if expression.byte_range() == (0..wrapped.len()) && check(expression)
        )
    })
}

#[cfg(test)]
mod tests {
    use super::{
        BracketCounter, Brackets, Embedded, has_separate_statements, holds_text,
        is_complete_javascript,
    };

    #[test]
    fn finds_where_a_fragment_ends() {
        use Embedded::{Expression, Module, Spread, Value};
        for (kind, source, expected) in [
            (Expression, "", true),
            (Expression, " /* a */ // b", true),
            (Expression, "/* ", false),
            (Expression, "'", false),
            (Expression, "'}'", true),
            (Expression, "/[}]/.test(x)", true),
            (Expression, "a, b", true),
            (Expression, "{a: 1}", true),
            (Expression, "a // b", true),
            (Expression, "a) + (b", false),
            (Expression, "a; b", false),
            (Expression, "x => <p>a</p>", true),
            (Expression, "a && b & c", true),
            (Expression, "<a href='/?b=1&c=2'>R&D &amp; we've</a>", true),
            (Value, "", false),
            (Value, "/* a */", false),
            (Value, "`}`", true),
            (Spread, "...a", true),
            (Spread, "...{a: 1}", true),
            (Spread, "a", false),
            (Spread, "...a, b", false),
            (Module, "import a from 'b'", true),
            (Module, "export const a = {", false),
            (Module, "import a from 'b'\n// c\nexport default a", true),
            (Module, "import a from 'b'\nconst c = 1", false),
            (Module, "import a few words", false),
        ] {
            assert_eq!(
                is_complete_javascript(source, kind),
                expected,
                "{kind:?} {source:?}"
            );
        }
    }

    #[test]
    fn finds_words_that_a_reader_may_see() {
        for (kind, source, expected) in [
            (Embedded::Expression, "a && <p>some text</p>", true),
            (Embedded::Expression, "a && <p>{b}</p>", false),
            (Embedded::Expression, "'some text'", true),
            (Embedded::Expression, "`some ${text}`", true),
            (Embedded::Expression, "' '", false),
            (Embedded::Expression, "f('some text')", false),
            (Embedded::Value, "'some text'", false),
            (Embedded::Value, "[{a: <p>text</p>}]", true),
            (Embedded::Spread, "...{a: <p>text</p>}", true),
            (Embedded::Module, "export const A = () => <p>text</p>", true),
            (Embedded::Module, "export const a = 'text'", false),
        ] {
            assert_eq!(holds_text(source, kind), expected, "{source:?}");
        }
    }

    #[test]
    fn counts_brackets_as_text_grows() {
        for (source, expected) in [
            ("{a: 1", Brackets::Open),
            ("[1, '}]'", Brackets::Open),
            ("a('\\'", Brackets::Open),
            ("{// it's\n", Brackets::MaybeOpen),
            ("{<p>", Brackets::MaybeOpen),
            ("{a: 1}", Brackets::Closed),
            ("'(' + 1", Brackets::Closed),
            ("a }", Brackets::Closed),
        ] {
            assert_eq!(
                BracketCounter::default().count(source),
                expected,
                "{source}"
            );
            let mut counter = BracketCounter::default();
            counter.count("(unrelated");
            for end in 1..source.len() {
                counter.count(&source[..end]);
            }
            assert_eq!(counter.count(source), expected, "{source}");
        }
    }

    #[test]
    fn finds_blank_lines_between_statements() {
        assert!(has_separate_statements("export const a = 1\n\nText"));
        assert!(!has_separate_statements(
            "export const a = 1\nexport const b = {\n\n}"
        ));
    }
}
