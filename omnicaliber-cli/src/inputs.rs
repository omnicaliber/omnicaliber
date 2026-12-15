//! Reads input arguments and selects formats; core owns each format's views (ADR 0055).
use std::path::Path;

use omnicaliber_core::execution::run_input::RunInput;
pub(crate) use omnicaliber_core::formats::Format;

/// Whether a command-line argument names standard input.
pub(crate) fn is_stdin(argument: &Path) -> bool {
    argument.as_os_str() == "-"
}

/// The input that a command-line argument names, when it is neither a directory
/// nor a glob. `cwd` is the working directory.
pub(crate) fn from_argument(cwd: &Path, argument: &Path) -> RunInput {
    if is_stdin(argument) {
        RunInput::stdin()
    } else {
        RunInput::file(cwd, argument)
    }
}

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

/// Whether findings on `input` can cite the file's own text. The configuration
/// isn't needed: every format that it can add is text, and a name that nothing
/// defines fails when the rules are selected.
pub(crate) fn is_text(named: Option<&str>, input: &RunInput) -> bool {
    Format::select(named, input.path()).map_or(true, Format::is_text)
}
