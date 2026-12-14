//! CLI format selection; core owns each format's views (ADR 0055).
use std::path::Path;

pub(crate) use omnicaliber_core::formats::Format;

/// Help for `--format`. A configuration can add formats, so the value is checked
/// once the configuration is loaded.
pub(crate) fn format_help() -> String {
    let names: Vec<_> = Format::all()
        .filter(|format| format.cli_supported())
        .map(Format::name)
        .collect();
    format!(
        "Override input format detection, including for stdin (Markdown by default): {}, or an extension from the configuration's `formats`. Doesn't change which files a directory or glob selects",
        names.join(", ")
    )
}

/// Whether findings on `path` can cite the file's own text. The configuration
/// isn't needed: every format that it can add is text, and a name that nothing
/// defines fails when the rules are selected.
pub(crate) fn is_text(named: Option<&str>, path: &Path) -> bool {
    Format::select(named, path).map_or(true, Format::is_text)
}
