//! Comments with original-byte evidence and a bounded syntactic context.
use crate::Language;
use std::ops::Range;
use tree_sitter::Node;

const COMMENT_KINDS: [&str; 3] = ["comment", "line_comment", "block_comment"];
const FUNCTION_KINDS: [&str; 11] = [
    "function_item",
    "function_definition",
    "class_definition",
    "decorated_definition",
    "function_declaration",
    "function_expression",
    "arrow_function",
    "method_definition",
    "generator_function_declaration",
    "impl_item",
    "class_declaration",
];

/// Context bound used when a caller does not choose one.
pub const DEFAULT_CONTEXT_BYTES: usize = 8000;

/// Comment text equal to its original source bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fragment {
    /// Literal text, without delimiters or conventional leading stars.
    pub text: String,
    /// Original UTF-8 byte range of `text`.
    pub span: Range<usize>,
}

/// One comment, or a run of adjacent standalone line comments of the same kind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Comment {
    /// Original byte range, including delimiters.
    pub span: Range<usize>,
    /// Body text in source order; joined, it forms one Markdown body.
    pub fragments: Vec<Fragment>,
    /// The following declaration or enclosing function, when one exists.
    /// This is a syntactic association, not a claim of semantic ownership.
    pub context: Option<Range<usize>>,
    /// False when the context was truncated, contains syntax errors, or is absent.
    pub context_complete: bool,
    /// Whether the comment uses a documentation form (`///`, `//!`, `/**`, `/*!`).
    pub documentation: bool,
}

/// A failure and its original source span, when the parser supplied one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtractionError {
    /// Failure text for callers that report the position separately.
    pub message: String,
    /// UTF-8 byte offsets. Missing tokens can have an empty span.
    pub span: Option<Range<usize>>,
}

impl From<String> for ExtractionError {
    fn from(message: String) -> Self {
        Self {
            message,
            span: None,
        }
    }
}

impl ExtractionError {
    pub(crate) fn tree_error(node: Node<'_>) -> Self {
        Self {
            message: "parse error".into(),
            span: Some(node.byte_range()),
        }
    }
}

/// Render errors for interfaces that carry only strings.
#[must_use]
pub fn error_messages(source: &str, errors: Vec<ExtractionError>) -> Vec<String> {
    let starts = std::cell::OnceCell::new();
    errors
        .into_iter()
        .map(|error| {
            let Some(span) = error.span else {
                return error.message;
            };
            let lines = starts.get_or_init(|| {
                let mut offsets = vec![0];
                for line in lines(source.as_bytes()) {
                    if line.ends_with(b"\n") || line.ends_with(b"\r") {
                        offsets.push(offsets.last().copied().unwrap_or_default() + line.len());
                    }
                }
                offsets
            });
            let line = lines.partition_point(|&offset| offset <= span.start);
            let column = span.start - lines[line - 1] + 1;
            format!(
                "{} at {line}:{column} (bytes {}..{})",
                error.message, span.start, span.end
            )
        })
        .collect()
}

/// Every usable comment in one snapshot, with the reasons extraction is incomplete.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Extraction {
    /// Comments in source order.
    pub comments: Vec<Comment>,
    /// Parse errors; usable comments survive them, but the extraction is incomplete.
    pub errors: Vec<ExtractionError>,
}

/// Extract comments from one immutable snapshot.
///
/// Strings that contain comment-like text are not comments. Parse errors keep
/// the comments the parser recovered and are reported in [`Extraction::errors`].
#[must_use]
pub fn extract_comments(source: &str, language: Language, context_bytes: usize) -> Extraction {
    if matches!(
        language,
        Language::TypeScript | Language::TypeScriptDefinition | Language::Tsx
    ) {
        return crate::typescript::comments(source, language, context_bytes);
    }
    from_tree(
        source,
        language.parse(source.as_bytes()).as_ref(),
        context_bytes,
    )
}

pub(crate) fn from_tree(
    source: &str,
    parsed: Result<&tree_sitter::Tree, &String>,
    context_bytes: usize,
) -> Extraction {
    let data = source.as_bytes();
    let tree = match parsed {
        Ok(tree) => tree,
        Err(error) => {
            return Extraction {
                comments: Vec::new(),
                errors: vec![error.clone().into()],
            };
        }
    };
    let mut comments = Vec::new();
    let mut errors = Vec::new();
    let mut stack: Vec<(Node<'_>, Option<Node<'_>>)> = vec![(tree.root_node(), None)];
    while let Some((node, following)) = stack.pop() {
        if node.is_error() || node.is_missing() {
            errors.push(ExtractionError::tree_error(node));
        }
        if is_comment(node) {
            // Nested Rust block comments belong to their outer comment.
            let span = node.byte_range();
            let raw = &data[span.clone()];
            let (context, context_complete) = context(node, following, data, context_bytes);
            comments.push(Comment {
                fragments: body_fragments(source, span.clone(), &mut errors),
                span,
                context,
                context_complete,
                documentation: is_documentation(raw),
            });
        } else {
            // Resolve following code once per sibling list; scanning forward from
            // every comment makes long comment runs expensive.
            let mut cursor = node.walk();
            let children: Vec<_> = node.named_children(&mut cursor).collect();
            let mut next_code = None;
            for child in children.into_iter().rev() {
                stack.push((child, next_code));
                if !is_comment(child) {
                    next_code = Some(child);
                }
            }
        }
    }
    if tree.root_node().has_error() && errors.is_empty() {
        errors.push("parser reported incomplete syntax".to_owned().into());
    }
    group(data, comments, errors)
}

pub(crate) fn group(
    data: &[u8],
    comments: Vec<Comment>,
    errors: Vec<ExtractionError>,
) -> Extraction {
    let mut grouped: Vec<Comment> = Vec::new();
    for comment in comments {
        let comment = match grouped.last_mut() {
            Some(previous) => absorb(data, previous, comment),
            None => Some(comment),
        };
        grouped.extend(comment);
    }
    Extraction {
        comments: grouped,
        errors,
    }
}

pub(crate) fn is_comment(node: Node<'_>) -> bool {
    COMMENT_KINDS.contains(&node.kind())
}

pub(crate) fn line_start(data: &[u8], offset: usize) -> usize {
    data[..offset]
        .iter()
        .rposition(|byte| *byte == b'\n')
        .map_or(0, |index| index + 1)
}

fn context(
    node: Node<'_>,
    following: Option<Node<'_>>,
    data: &[u8],
    maximum: usize,
) -> (Option<Range<usize>>, bool) {
    // A leading comment describes the following declaration; an inline comment
    // uses its enclosing function. Neither association proves semantic ownership.
    let mut parent = node.parent();
    while let Some(candidate) = parent {
        if FUNCTION_KINDS.contains(&candidate.kind()) {
            break;
        }
        parent = candidate.parent();
    }
    let trailing = !is_blank(&data[line_start(data, node.start_byte())..node.start_byte()]);
    let candidate = if trailing {
        parent.or_else(|| node.prev_named_sibling())
    } else {
        following
            .filter(|following| FUNCTION_KINDS.contains(&following.kind()))
            .or(parent)
            .or(following)
    };
    let Some(candidate) = candidate else {
        return (None, false);
    };
    bounded(
        data,
        candidate.byte_range(),
        maximum,
        !candidate.has_error(),
    )
}

pub(crate) fn bounded(
    data: &[u8],
    span: Range<usize>,
    maximum: usize,
    valid: bool,
) -> (Option<Range<usize>>, bool) {
    let start = span.start;
    let mut end = span.end;
    let complete = end - start <= maximum && valid;
    if end - start > maximum {
        // Truncation is explicit; the retained span must still be valid UTF-8.
        end = start + maximum;
        while end > start && data[end] & 0xC0 == 0x80 {
            end -= 1;
        }
    }
    (Some(start..end), complete)
}

/// Split after `\n`, `\r\n`, or a lone `\r`, keeping the terminators.
fn lines(bytes: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut rest = bytes;
    std::iter::from_fn(move || {
        if rest.is_empty() {
            return None;
        }
        let end = rest
            .iter()
            .position(|byte| matches!(byte, b'\n' | b'\r'))
            .map_or(rest.len(), |index| {
                if rest[index] == b'\r' && rest.get(index + 1) == Some(&b'\n') {
                    index + 2
                } else {
                    index + 1
                }
            });
        let (line, remainder) = rest.split_at(end);
        rest = remainder;
        Some(line)
    })
}

pub(crate) fn body_fragments(
    source: &str,
    span: Range<usize>,
    errors: &mut Vec<ExtractionError>,
) -> Vec<Fragment> {
    let data = source.as_bytes();
    let raw = &data[span.clone()];
    let block = raw.starts_with(b"/*");
    let (mut start, mut end) = (span.start, span.end);
    if raw.starts_with(b"//") {
        // Strip every leading slash so banners such as `////` keep only their text.
        start += if raw.starts_with(b"//!") {
            3
        } else {
            raw.iter().take_while(|byte| **byte == b'/').count()
        };
    } else if raw.starts_with(b"#") {
        start += raw.iter().take_while(|byte| **byte == b'#').count();
    } else {
        start += if (raw.starts_with(b"/**") || raw.starts_with(b"/*!")) && raw.len() > 4 {
            3
        } else {
            2
        };
        end = end.saturating_sub(2);
    }
    if start > end {
        return Vec::new();
    }
    let mut fragments = Vec::new();
    let mut offset = start;
    for line in lines(&data[start..end]) {
        let content = trim_newlines(line);
        let stripped = trim_blanks(content);
        let mut left = 0;
        if block && stripped.starts_with(b"*") {
            left = content.len() - stripped.len() + 1;
        }
        if content.get(left..=left) == Some(b" ") {
            left += 1;
        }
        let range = if left < content.len() {
            Some(offset + left..offset + content.len())
        } else if line.len() > content.len() {
            Some(offset + content.len()..offset + line.len())
        } else {
            None
        };
        if let Some(range) = range {
            match source.get(range.clone()) {
                Some(text) => fragments.push(Fragment {
                    text: text.to_owned(),
                    span: range,
                }),
                None => errors.push(
                    format!(
                        "comment text at bytes {}..{} splits a character",
                        range.start, range.end
                    )
                    .into(),
                ),
            }
        }
        offset += line.len();
    }
    fragments
}

/// Rustdoc and `JSDoc` markers. Banners such as `////` and `/***`, and the empty
/// `/**/`, are ordinary comments in both languages.
pub(crate) fn is_documentation(raw: &[u8]) -> bool {
    raw.starts_with(b"//!")
        || raw.starts_with(b"/*!")
        || (raw.starts_with(b"///") && !raw.starts_with(b"////"))
        || (raw.starts_with(b"/**") && !raw.starts_with(b"/***") && raw != b"/**/")
}

/// ASCII whitespace as `bytes.isspace` defines it in Python, including the
/// vertical tab that `u8::is_ascii_whitespace` omits.
pub(crate) fn is_blank(bytes: &[u8]) -> bool {
    bytes
        .iter()
        .all(|byte| matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | 0x0B | 0x0C))
}

fn trim_newlines(bytes: &[u8]) -> &[u8] {
    let end = bytes
        .iter()
        .rposition(|byte| !matches!(byte, b'\r' | b'\n'))
        .map_or(0, |index| index + 1);
    &bytes[..end]
}

fn trim_blanks(bytes: &[u8]) -> &[u8] {
    let start = bytes
        .iter()
        .position(|byte| !matches!(byte, b' ' | b'\t'))
        .unwrap_or(bytes.len());
    &bytes[start..]
}

/// Merge `comment` into `previous` when both are standalone line comments of the
/// same documentation kind on consecutive lines. Returns the comment otherwise.
fn absorb(data: &[u8], previous: &mut Comment, comment: Comment) -> Option<Comment> {
    let mut previous_end = previous.span.end;
    while previous_end > previous.span.start && matches!(data[previous_end - 1], b'\r' | b'\n') {
        previous_end -= 1;
    }
    let Some(gap) = data.get(previous_end..comment.span.start) else {
        return Some(comment);
    };
    let standalone = is_blank(&data[line_start(data, previous.span.start)..previous.span.start]);
    let line = |start: usize| {
        let rest = &data[start..];
        rest.starts_with(b"//") || rest.starts_with(b"#")
    };
    if !(line(previous.span.start)
        && line(comment.span.start)
        && data[previous.span.start] == data[comment.span.start]
        && standalone
        && is_blank(gap)
        && gap.split(|byte| *byte == b'\n').count() == 2
        && previous.documentation == comment.documentation)
    {
        return Some(comment);
    }
    previous.span.end = comment.span.end;
    if comment.fragments.is_empty() && !previous.fragments.is_empty() {
        let newline = previous_end + gap.iter().position(|byte| *byte == b'\n').unwrap_or(0);
        previous.fragments.push(Fragment {
            text: "\n".into(),
            span: newline..newline + 1,
        });
    }
    previous.fragments.extend(comment.fragments);
    previous.context = comment.context;
    previous.context_complete = comment.context_complete;
    None
}

#[cfg(test)]
mod tests {
    use super::{DEFAULT_CONTEXT_BYTES, extract_comments};
    use crate::Language;

    fn extract(source: &str, language: Language) -> super::Extraction {
        extract_comments(source, language, DEFAULT_CONTEXT_BYTES)
    }

    #[test]
    fn unicode_crlf_and_strings() {
        let source =
            "const x = \"// not a comment\";\r\n// café rationale\r\nfunction f() { return 1; }";
        let result = extract(source, Language::JavaScript);
        assert_eq!(result.errors, Vec::<crate::ExtractionError>::new());
        let [comment] = result.comments.as_slice() else {
            panic!("expected one comment: {result:?}");
        };
        let fragment = &comment.fragments[0];
        assert_eq!(fragment.text, "café rationale");
        assert_eq!(&source[fragment.span.clone()], "café rationale");
        assert!(comment.context_complete);
    }

    #[test]
    fn documentation_lines_group_for_markdown() {
        let result = extract(
            "/// A [link](./file.md)\n/// with continuation.\nfn f() {}",
            Language::Rust,
        );
        let [comment] = result.comments.as_slice() else {
            panic!("expected one grouped comment: {result:?}");
        };
        assert!(comment.documentation);
        assert_eq!(comment.fragments.len(), 2);
    }

    #[test]
    fn banners_are_ordinary_comments() {
        let result = extract(
            "//// banner\n/*** box ***/\n/**/\nfn f() {}",
            Language::Rust,
        );
        assert_eq!(result.comments.len(), 3, "{result:?}");
        assert!(result.comments.iter().all(|comment| !comment.documentation));
        assert_eq!(result.comments[0].fragments[0].text, "banner");
        assert!(super::is_documentation(b"/** doc */"));
        assert!(super::is_documentation(b"/// doc"));
    }

    #[test]
    fn vertical_tab_counts_as_blank_when_grouping() {
        let result = extract("// a\n// b\n\x0B// c\nfn f() {}", Language::Rust);
        let [comment] = result.comments.as_slice() else {
            panic!("expected one grouped comment: {result:?}");
        };
        assert_eq!(comment.fragments.len(), 3);
    }

    #[test]
    fn long_comment_header_keeps_following_context() {
        let source = format!("{}fn f() {{}}", "// rationale\n".repeat(3000));
        let result = extract(&source, Language::Rust);
        assert_eq!(result.errors, Vec::<crate::ExtractionError>::new());
        let [comment] = result.comments.as_slice() else {
            panic!("expected one grouped comment");
        };
        assert_eq!(comment.fragments.len(), 3000);
        let context = comment.context.clone().unwrap_or_default();
        assert_eq!(&source[context], "fn f() {}");
        assert!(comment.context_complete);
    }

    #[test]
    fn markdown_indentation_is_preserved() {
        let result = extract("///     code_sample();\nfn f() {}", Language::Rust);
        assert_eq!(result.comments[0].fragments[0].text, "    code_sample();");
    }

    #[test]
    fn trailing_comment_keeps_preceding_code_context() {
        let source = "fn first() {} // trailing\n// leading\nfn second() {}";
        let comments = extract(source, Language::Rust).comments;
        let contexts: Vec<_> = comments
            .iter()
            .map(|comment| &source[comment.context.clone().unwrap_or_default()])
            .collect();
        assert_eq!(contexts, ["fn first() {}", "fn second() {}"]);
    }

    #[test]
    fn parse_failure_retains_comments() {
        let result = extract("// useful rationale\nfn f( {", Language::Rust);
        assert_ne!(result.errors.len(), 0);
        assert_eq!(result.comments[0].fragments[0].text, "useful rationale");
    }

    #[test]
    fn truncation_is_explicit_and_keeps_utf8() {
        let source = format!(
            "// rationale\nfn f() {{ let x = \"{}\"; }}",
            "é".repeat(200)
        );
        let result = extract_comments(&source, Language::Rust, 80);
        let comment = &result.comments[0];
        assert!(!comment.context_complete);
        let context = comment.context.clone().unwrap_or_default();
        assert!(context.len() <= 80);
        assert!(source.get(context).is_some());
    }

    #[test]
    fn tsx_and_nested_rust_comment() {
        assert_eq!(
            extract("const x = <div>{/* reason */}</div>;", Language::Tsx)
                .comments
                .len(),
            1
        );
        assert_eq!(
            extract("/* outer /* inner */ end */ fn f() {}", Language::Rust)
                .comments
                .len(),
            1
        );
    }

    #[test]
    fn block_comments_strip_delimiters_and_leading_stars() {
        let source = "/**\n * First line.\n * Second line.\n */\nfunction f() {}";
        let result = extract(source, Language::TypeScript);
        let texts: Vec<_> = result.comments[0]
            .fragments
            .iter()
            .map(|fragment| fragment.text.as_str())
            .collect();
        assert_eq!(texts, ["\n", "First line.", "Second line."]);
        for fragment in &result.comments[0].fragments {
            assert_eq!(&source[fragment.span.clone()], fragment.text);
        }
    }

    #[test]
    fn separated_and_mixed_comments_stay_apart() {
        let source = "// first\n\n// second\n/// doc\nfn f() {}";
        let result = extract(source, Language::Rust);
        assert_eq!(result.comments.len(), 3);
        assert!(result.comments[2].documentation);
    }

    #[test]
    fn python_hash_comments_group_and_strings_are_not_comments() {
        let source = "x = '# not a comment'\n# first\n## second\ndef f():\n    pass\n";
        let result = extract(source, Language::Python);
        assert_eq!(result.errors, Vec::<crate::ExtractionError>::new());
        let [comment] = result.comments.as_slice() else {
            panic!("expected one grouped comment: {result:?}");
        };
        let texts: Vec<_> = comment.fragments.iter().map(|f| f.text.as_str()).collect();
        assert_eq!(texts, ["first", "second"]);
        assert!(!comment.documentation);
        let context = comment.context.clone().unwrap_or_default();
        assert_eq!(&source[context], "def f():\n    pass");
    }

    #[test]
    fn empty_line_comment_keeps_its_separator() {
        let source = "// first\n//\n// third\nfunction f() {}";
        let result = extract(source, Language::JavaScript);
        let [comment] = result.comments.as_slice() else {
            panic!("expected one grouped comment: {result:?}");
        };
        let texts: Vec<_> = comment.fragments.iter().map(|f| f.text.as_str()).collect();
        assert_eq!(texts, ["first", "\n", "third"]);
        for fragment in &comment.fragments {
            assert_eq!(&source[fragment.span.clone()], fragment.text);
        }
    }
}
