//! What the command line checks about the rules that compare files, before core's run
//! starts them (ADR 0064).
use std::path::{Path, PathBuf};

use omnicaliber_core::{
    config::Config,
    execution::{file_sets::DueFileSets, run::display_name as name},
    extractors::ConfiguredPrograms,
    plugins::{Host, Requested},
};

/// Reject a member that a baseline can't name.
///
/// # Errors
/// Names the rule and the first member outside `base`, the current directory.
pub(crate) fn require_baseline_paths(due: &DueFileSets, base: &Path) -> Result<(), String> {
    for rule in &due.rules {
        if let Some(member) = rule
            .members()
            .map(|member| name(base, member))
            .find(|member| Path::new(member).is_absolute())
        {
            return Err(format!(
                "{}: {member} is outside the current directory, so a baseline can't hold its \
                 findings; run from the configuration's directory",
                rule.id()
            ));
        }
    }
    Ok(())
}

/// Read command-line arguments before anything expands or filters them.
pub(crate) fn requested(arguments: &[PathBuf]) -> Vec<Requested> {
    arguments
        .iter()
        .filter_map(|argument| Requested::from_argument(argument))
        .collect()
}

/// Whether a run on `arguments` needs a file-set rule. `selected` holds the rules
/// that the caller named.
///
/// # Errors
/// Reports a configuration that doesn't compile.
pub(crate) fn reaches(
    config: &Config,
    root: &Path,
    selected: &[String],
    arguments: &[PathBuf],
) -> Result<bool, String> {
    let config = config
        .clone()
        .compile(&crate::composition::registry()?, root)?;
    let host = Host::new(config, ConfiguredPrograms::Allowed)?;
    let requested = requested(arguments);
    Ok(host
        .file_sets(selected)?
        .iter()
        .any(|rule| rule.due(&requested)))
}
