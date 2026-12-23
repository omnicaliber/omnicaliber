//! Key-path declarations from JSON, YAML, and TOML configuration files.
//!
//! Each mapping key becomes a `key` declaration named by its dotted key
//! path, such as `upload.max_bytes`. A `.` or `\` inside one key is escaped with
//! a backslash, so every path names one key. Array items have no key and are
//! not declarations. Collections are declared but not evaluable.
use omnicaliber_syntax::{Declaration, Declarations, Fragment, Kind, Value, canonical_decimal};
use std::ops::Range;

use crate::artifacts::markdown::{FrontMatterNode, FrontMatterValue, front_matter};

/// A configuration format with first-party declarations.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ConfigFormat {
    /// Strict JSON, which has no comments.
    Json,
    /// A single YAML document.
    Yaml,
    /// TOML.
    Toml,
}

impl ConfigFormat {
    /// Recognize an ASCII-case-insensitive extension without its leading dot.
    #[must_use]
    pub fn from_extension(extension: &str) -> Option<Self> {
        match extension.to_ascii_lowercase().as_str() {
            "json" => Some(Self::Json),
            "yaml" | "yml" => Some(Self::Yaml),
            "toml" => Some(Self::Toml),
            _ => None,
        }
    }

    /// Canonical name used in cache keys and reports.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Json => "json",
            Self::Yaml => "yaml",
            Self::Toml => "toml",
        }
    }
}

/// Extract key-path declarations, with the comment lines directly above each
/// YAML or TOML key as its leading comments.
///
/// A file that does not parse yields an error and no declarations.
#[must_use]
pub fn extract_config_declarations(source: &str, format: ConfigFormat) -> Declarations {
    config_facts(source, format, true).0
}

/// Include unnamed scalar spans so a comment reader can skip their contents.
pub(crate) fn config_facts(
    source: &str,
    format: ConfigFormat,
    declarations: bool,
) -> (Declarations, Vec<Range<usize>>) {
    let mut walker = Walker {
        source,
        declarations: Vec::new(),
        values: Vec::new(),
    };
    let result = match format {
        ConfigFormat::Json if !declarations => Ok(()),
        ConfigFormat::Json => walker.json(),
        ConfigFormat::Yaml => walker.yaml(declarations),
        ConfigFormat::Toml => walker.toml(declarations),
    };
    if let Err(error) = result {
        return (
            Declarations {
                declarations: Vec::new(),
                errors: vec![error],
            },
            Vec::new(),
        );
    }
    if !declarations {
        return (Declarations::default(), walker.values);
    }
    if format != ConfigFormat::Json {
        walker.attach_comments();
    }
    let mut declarations = walker.declarations;
    declarations.sort_by_key(|declaration| (declaration.span.start, declaration.name_span.start));
    (
        Declarations {
            declarations,
            errors: Vec::new(),
        },
        walker.values,
    )
}

/// Join key-path segments, escaping `.` and `\` within a segment.
#[must_use]
pub fn key_path(segments: &[String]) -> String {
    segments
        .iter()
        .map(|segment| segment.replace('\\', "\\\\").replace('.', "\\."))
        .collect::<Vec<_>>()
        .join(".")
}

struct Walker<'a> {
    source: &'a str,
    declarations: Vec<Declaration>,
    /// Every scalar value's source range; comment scanning never crosses one.
    values: Vec<Range<usize>>,
}

impl Walker<'_> {
    fn declare(
        &mut self,
        path: &[String],
        name_span: Range<usize>,
        value_span: Option<Range<usize>>,
        value: Value,
    ) {
        let end = value_span
            .as_ref()
            .map_or(name_span.end, |span| span.end.max(name_span.end));
        if let Some(span) = &value_span {
            self.values.push(span.clone());
        }
        self.declarations.push(Declaration {
            operator: None,
            operand: Vec::new(),
            parts: Vec::new(),
            name: key_path(path),
            kind: Kind::Key,
            span: name_span.start..end,
            name_span,
            value_span,
            value,
            leading_comments: Vec::new(),
        });
    }

    fn json(&mut self) -> Result<(), String> {
        serde_json::from_str::<serde_json::Value>(self.source)
            .map_err(|error| error.to_string())?;
        let mut cursor = 0;
        self.json_value(&mut cursor, &mut Vec::new(), None)
    }

    fn json_value(
        &mut self,
        cursor: &mut usize,
        path: &mut Vec<String>,
        key: Option<Range<usize>>,
    ) -> Result<(), String> {
        whitespace(self.source, cursor);
        let start = *cursor;
        let opening = self.source.as_bytes().get(start).copied();
        if matches!(opening, Some(b'{' | b'[')) {
            let object = opening == Some(b'{');
            if let Some(key) = key {
                let kind = if object { "object" } else { "array" };
                self.declare(path, key, None, Value::NotEvaluable(kind.into()));
            }
            *cursor += 1;
            whitespace(self.source, cursor);
            let closing = if object { b'}' } else { b']' };
            while self.source.as_bytes().get(*cursor) != Some(&closing) {
                if object {
                    let key_start = *cursor;
                    let name = json_scalar(self.source, cursor)?;
                    let name = name.as_str().ok_or("expected object key")?.to_owned();
                    let key_span = key_start..*cursor;
                    whitespace(self.source, cursor);
                    *cursor += 1; // colon
                    path.push(name);
                    self.json_value(cursor, path, Some(key_span))?;
                    path.pop();
                } else {
                    // Array items have no key path; walk them only to skip them.
                    let mut ignored = Walker {
                        source: self.source,
                        declarations: Vec::new(),
                        values: Vec::new(),
                    };
                    ignored.json_value(cursor, &mut Vec::new(), None)?;
                }
                whitespace(self.source, cursor);
                if self.source.as_bytes().get(*cursor) == Some(&b',') {
                    *cursor += 1;
                    whitespace(self.source, cursor);
                }
            }
            *cursor += 1;
            return Ok(());
        }
        let decoded = json_scalar(self.source, cursor)?;
        if let Some(key) = key {
            let span = start..*cursor;
            let value = match decoded {
                serde_json::Value::String(text) => Value::String(text),
                serde_json::Value::Bool(flag) => Value::Boolean(flag),
                serde_json::Value::Null => Value::Null,
                serde_json::Value::Number(_) => number(&self.source[span.clone()]),
                _ => Value::NotEvaluable("expression".into()),
            };
            self.declare(path, key, Some(span), value);
        }
        Ok(())
    }

    fn yaml(&mut self, declarations: bool) -> Result<(), String> {
        let root =
            front_matter::load_file(self.source).map_err(|error| error.in_file(self.source))?;
        let Some(root) = root else {
            return Ok(());
        };
        if matches!(root.value, FrontMatterValue::Mapping(_)) {
            self.yaml_mapping(&root, &mut Vec::new(), declarations);
        } else {
            self.yaml_scalars(&root);
        }
        Ok(())
    }

    fn yaml_mapping(&mut self, node: &FrontMatterNode, path: &mut Vec<String>, declarations: bool) {
        let FrontMatterValue::Mapping(entries) = &node.value else {
            return;
        };
        for (key, value) in entries {
            let Some(name) = key.as_str() else { continue };
            if !declarations {
                if matches!(value.value, FrontMatterValue::Mapping(_)) {
                    self.yaml_mapping(value, path, false);
                } else {
                    self.yaml_scalars(value);
                }
                continue;
            }
            path.push(name.to_owned());
            let scalar = Some(value.span.clone());
            let (span, typed) = match &value.value {
                FrontMatterValue::String(text) => (scalar, Value::String(text.clone())),
                FrontMatterValue::Integer(integer) => (scalar, Value::Number(integer.to_string())),
                FrontMatterValue::Float(_) => (scalar, number(&self.source[value.span.clone()])),
                FrontMatterValue::Boolean(flag) => (scalar, Value::Boolean(*flag)),
                FrontMatterValue::Null if value.span.is_empty() => (None, Value::Null),
                FrontMatterValue::Null => (scalar, Value::Null),
                FrontMatterValue::Sequence(_) => {
                    // Items have no key path, but their text is never a comment.
                    self.yaml_scalars(value);
                    (None, Value::NotEvaluable("sequence".into()))
                }
                FrontMatterValue::Mapping(_) => (None, Value::NotEvaluable("mapping".into())),
            };
            self.declare(path, key.span.clone(), span, typed);
            self.yaml_mapping(value, path, true);
            path.pop();
        }
    }

    /// Record every scalar range under `node` without declaring it.
    fn yaml_scalars(&mut self, node: &FrontMatterNode) {
        match &node.value {
            FrontMatterValue::Sequence(items) => {
                for item in items {
                    self.yaml_scalars(item);
                }
            }
            FrontMatterValue::Mapping(entries) => {
                for (_, value) in entries {
                    self.yaml_scalars(value);
                }
            }
            _ if !node.span.is_empty() => self.values.push(node.span.clone()),
            _ => {}
        }
    }

    /// Record the range of every value in `item` without declaring it.
    fn toml_scalars(&mut self, item: &toml_edit::Item) {
        match item {
            toml_edit::Item::Value(value) => self.toml_value_scalars(value),
            toml_edit::Item::Table(table) => {
                for (_, child) in table {
                    self.toml_scalars(child);
                }
            }
            toml_edit::Item::ArrayOfTables(tables) => {
                for table in tables {
                    for (_, child) in table {
                        self.toml_scalars(child);
                    }
                }
            }
            toml_edit::Item::None => {}
        }
    }

    fn toml_value_scalars(&mut self, value: &toml_edit::Value) {
        match value {
            toml_edit::Value::Array(items) => {
                for item in items {
                    self.toml_value_scalars(item);
                }
            }
            toml_edit::Value::InlineTable(table) => {
                for (_, child) in table {
                    self.toml_value_scalars(child);
                }
            }
            _ => self.values.extend(value.span()),
        }
    }

    fn toml(&mut self, declarations: bool) -> Result<(), String> {
        let document =
            toml_edit::Document::parse(self.source).map_err(|error| error.to_string())?;
        self.toml_table(document.as_table(), &mut Vec::new(), declarations);
        Ok(())
    }

    fn toml_table(&mut self, table: &toml_edit::Table, path: &mut Vec<String>, declarations: bool) {
        for (name, item) in table {
            if !declarations {
                match item {
                    toml_edit::Item::Table(child) => self.toml_table(child, path, false),
                    toml_edit::Item::Value(value) if value.span().is_some() => {
                        self.values.extend(value.span());
                    }
                    _ => self.toml_scalars(item),
                }
                continue;
            }
            path.push(name.to_owned());
            let name_span = table.key(name).and_then(toml_edit::Key::span);
            match item {
                toml_edit::Item::Value(value) => self.toml_entry(name_span, value, path),
                toml_edit::Item::Table(child) => {
                    if let Some(name_span) = name_span {
                        self.declare(path, name_span, None, Value::NotEvaluable("table".into()));
                    }
                    self.toml_table(child, path, true);
                }
                toml_edit::Item::ArrayOfTables(_) => {
                    // Its tables have no key path, but their text is never a comment.
                    self.toml_scalars(item);
                    if let Some(name_span) = name_span {
                        self.declare(
                            path,
                            name_span,
                            None,
                            Value::NotEvaluable("array of tables".into()),
                        );
                    }
                }
                toml_edit::Item::None => {}
            }
            path.pop();
        }
    }

    fn toml_entry(
        &mut self,
        name_span: Option<Range<usize>>,
        value: &toml_edit::Value,
        path: &mut Vec<String>,
    ) {
        let typed = self.toml_value(value);
        if let toml_edit::Value::Array(_) = value {
            self.toml_value_scalars(value);
        }
        if let Some(name_span) = name_span {
            self.declare(path, name_span, value.span(), typed);
        }
        if let toml_edit::Value::InlineTable(table) = value {
            for (name, child) in table {
                path.push(name.to_owned());
                let span = table.key(name).and_then(toml_edit::Key::span);
                self.toml_entry(span, child, path);
                path.pop();
            }
        }
    }

    fn toml_value(&self, value: &toml_edit::Value) -> Value {
        match value {
            toml_edit::Value::String(text) => Value::String(text.value().clone()),
            toml_edit::Value::Integer(integer) => Value::Number(integer.value().to_string()),
            toml_edit::Value::Float(_) => value.span().map_or_else(
                || Value::NotEvaluable("number outside the supported range".into()),
                |span| number(&self.source[span].replace('_', "")),
            ),
            toml_edit::Value::Boolean(flag) => Value::Boolean(*flag.value()),
            toml_edit::Value::Datetime(_) => Value::NotEvaluable("date-time".into()),
            toml_edit::Value::Array(_) => Value::NotEvaluable("array".into()),
            toml_edit::Value::InlineTable(_) => Value::NotEvaluable("table".into()),
        }
    }

    /// Attach the `#` comment lines directly above each key's line. Scanning
    /// stops at a blank line, at a non-comment line, and at the end of the
    /// previous scalar, so lines inside a multi-line string never count. YAML
    /// block scalars report only their indicator's range; after one, a comment
    /// line must be indented no deeper than the key, because the block's content
    /// is indented deeper than the key that owns it.
    fn attach_comments(&mut self) {
        self.values.sort_by_key(|span| span.end);
        let source = self.source;
        for declaration in &mut self.declarations {
            let line = line_start(source, declaration.name_span.start);
            let previous =
                self.values[..self.values.partition_point(|span| span.end <= line)].last();
            // A block scalar's range ends after the next line's indentation.
            let floor = previous.map_or(0, |span| {
                let start = line_start(source, span.end);
                if source[start..span.end]
                    .trim_start_matches([' ', '\t'])
                    .is_empty()
                {
                    start
                } else {
                    span.end
                }
            });
            let block = previous.is_some_and(|span| source[span.clone()].starts_with(['|', '>']));
            let indent = block.then(|| declaration.name_span.start - line);
            declaration.leading_comments = hash_comments_above(source, line, floor, indent);
        }
    }
}

fn number(spelling: &str) -> Value {
    canonical_decimal(spelling).map_or_else(
        || Value::NotEvaluable("number outside the supported range".into()),
        Value::Number,
    )
}

fn whitespace(source: &str, cursor: &mut usize) {
    while source
        .as_bytes()
        .get(*cursor)
        .is_some_and(u8::is_ascii_whitespace)
    {
        *cursor += 1;
    }
}

// The whole document was checked by serde_json; decode each scalar with the
// same parser so escapes cannot diverge.
fn json_scalar(source: &str, cursor: &mut usize) -> Result<serde_json::Value, String> {
    let mut stream =
        serde_json::Deserializer::from_str(&source[*cursor..]).into_iter::<serde_json::Value>();
    let value = stream
        .next()
        .ok_or("expected JSON value")?
        .map_err(|error| error.to_string())?;
    *cursor += stream.byte_offset();
    Ok(value)
}

fn line_start(source: &str, offset: usize) -> usize {
    source[..offset].rfind('\n').map_or(0, |index| index + 1)
}

fn hash_comments_above(
    source: &str,
    line: usize,
    floor: usize,
    max_indent: Option<usize>,
) -> Vec<Fragment> {
    let mut fragments = Vec::new();
    let mut end = line;
    while end > floor {
        let start = line_start(source, end - 1);
        if start < floor {
            break;
        }
        let text = source[start..end].trim_end_matches(['\n', '\r']);
        let indent = text.len() - text.trim_start_matches([' ', '\t']).len();
        let Some(body) = text[indent..].strip_prefix('#') else {
            break;
        };
        if max_indent.is_some_and(|max| indent > max) {
            break;
        }
        let body = body.trim_start_matches('#');
        let body = body.strip_prefix(' ').unwrap_or(body);
        if !body.is_empty() {
            let offset = start + text.len() - body.len();
            fragments.push(Fragment {
                text: body.to_owned(),
                span: offset..offset + body.len(),
            });
        }
        end = start;
    }
    fragments.reverse();
    fragments
}

#[cfg(test)]
mod tests {
    use super::*;

    fn summary(source: &str, format: ConfigFormat) -> Vec<(String, Value, Vec<String>)> {
        let result = extract_config_declarations(source, format);
        assert_eq!(result.errors, Vec::<String>::new());
        for declaration in &result.declarations {
            for fragment in &declaration.leading_comments {
                assert_eq!(&source[fragment.span.clone()], fragment.text);
            }
            if let Some(span) = &declaration.value_span {
                assert!(source.get(span.clone()).is_some());
            }
        }
        result
            .declarations
            .into_iter()
            .map(|declaration| {
                (
                    declaration.name,
                    declaration.value,
                    declaration
                        .leading_comments
                        .into_iter()
                        .map(|fragment| fragment.text)
                        .collect(),
                )
            })
            .collect()
    }

    fn number(value: &str) -> Value {
        Value::Number(value.into())
    }

    #[test]
    fn json_key_paths_and_typed_values() {
        let source = r#"{"upload": {"max_bytes": 1e7, "name": "aA", "on": true, "none": null, "list": [{"x": 1}]}, "a.b": 2}"#;
        let declarations = summary(source, ConfigFormat::Json);
        let names: Vec<_> = declarations
            .iter()
            .map(|(name, value, _)| (name.as_str(), value.clone()))
            .collect();
        assert_eq!(
            names,
            [
                ("upload", Value::NotEvaluable("object".into())),
                ("upload.max_bytes", number("10000000")),
                ("upload.name", Value::String("aA".into())),
                ("upload.on", Value::Boolean(true)),
                ("upload.none", Value::Null),
                ("upload.list", Value::NotEvaluable("array".into())),
                ("a\\.b", number("2")),
            ]
        );
        let result = extract_config_declarations(source, ConfigFormat::Json);
        let max = &result.declarations[1];
        assert_eq!(&source[max.name_span.clone()], "\"max_bytes\"");
        assert_eq!(&source[max.value_span.clone().unwrap_or_default()], "1e7");
    }

    #[test]
    fn yaml_comments_and_block_scalars() {
        let source = "# file header\n\nupload:\n  # omnicaliber-sync: /limits.json#upload.max_bytes\n  max_bytes: 10000000\n  text: |\n    # not a comment\n  # after block\n  ratio: 0.50\n  quoted: \"1000\"\n  empty:\n";
        let declarations = summary(source, ConfigFormat::Yaml);
        assert_eq!(
            declarations,
            [
                (
                    "upload".into(),
                    Value::NotEvaluable("mapping".into()),
                    vec![]
                ),
                (
                    "upload.max_bytes".into(),
                    number("10000000"),
                    vec!["omnicaliber-sync: /limits.json#upload.max_bytes".into()]
                ),
                (
                    "upload.text".into(),
                    Value::String("# not a comment\n".into()),
                    vec![]
                ),
                (
                    "upload.ratio".into(),
                    number("0.5"),
                    vec!["after block".into()]
                ),
                ("upload.quoted".into(), Value::String("1000".into()), vec![]),
                ("upload.empty".into(), Value::Null, vec![]),
            ]
        );
    }

    #[test]
    fn toml_tables_dotted_keys_and_comments() {
        let source = "title = \"\"\"\n# not a comment\n\"\"\"\n# omnicaliber-sync: /web/src/limits.ts#MAX\nmax = 10_000_000\nratio = 1.5e3\nwhen = 1979-05-27\n\n[upload]\n## limit\nmax_bytes = 0x10\nnested.flag = true\npoint = { x = 1 }\n";
        let declarations = summary(source, ConfigFormat::Toml);
        let names: Vec<_> = declarations
            .iter()
            .map(|(name, value, comments)| (name.as_str(), value.clone(), comments.clone()))
            .collect();
        assert_eq!(
            names,
            [
                ("title", Value::String("# not a comment\n".into()), vec![]),
                (
                    "max",
                    number("10000000"),
                    vec!["omnicaliber-sync: /web/src/limits.ts#MAX".to_owned()]
                ),
                ("ratio", number("1500"), vec![]),
                ("when", Value::NotEvaluable("date-time".into()), vec![]),
                ("upload", Value::NotEvaluable("table".into()), vec![]),
                ("upload.max_bytes", number("16"), vec!["limit".to_owned()]),
                ("upload.nested", Value::NotEvaluable("table".into()), vec![]),
                ("upload.nested.flag", Value::Boolean(true), vec![]),
                ("upload.point", Value::NotEvaluable("table".into()), vec![]),
                ("upload.point.x", number("1"), vec![]),
            ]
        );
    }

    #[test]
    fn text_inside_unnamed_values_is_never_a_comment() {
        let yaml = "items:\n  - |\n    # omnicaliber-sync: x\nnext: 1\n";
        let declarations = summary(yaml, ConfigFormat::Yaml);
        assert_eq!(declarations[1].0, "next");
        assert!(declarations[1].2.is_empty(), "{declarations:?}");
        let toml = "[[t]]\ntext = \"\"\"\n# omnicaliber-sync: x\n\"\"\"\n[n]\nnext = 1\n";
        let declarations = summary(toml, ConfigFormat::Toml);
        assert!(
            declarations
                .iter()
                .any(|(name, _, comments)| name == "n" && comments.is_empty()),
            "{declarations:?}"
        );
        let toml = "list = [\n  \"\"\"\n# omnicaliber-sync: x\n\"\"\",\n]\nnext = 1\n";
        let declarations = summary(toml, ConfigFormat::Toml);
        assert!(declarations[1].2.is_empty(), "{declarations:?}");
    }

    #[test]
    fn malformed_files_are_errors() {
        for (source, format) in [
            ("{", ConfigFormat::Json),
            ("a: [", ConfigFormat::Yaml),
            ("a = ", ConfigFormat::Toml),
            ("a: 1\n---\nb: 2\n", ConfigFormat::Yaml),
        ] {
            let result = extract_config_declarations(source, format);
            assert_eq!(result.declarations, []);
            assert_eq!(result.errors.len(), 1, "{source}");
        }
    }
}
