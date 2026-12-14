//! Override patterns that select none of a run's files.
// Cargo-pup 0.1.9 allowlists require ungrouped imports.

use super::ScopedConfig;
use std::path::Path;

/// An override with at least one `files` pattern that selects no given file.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UnmatchedOverride {
    /// Position in the configuration's `overrides` array, from zero.
    pub index: usize,
    /// Whether another pattern selects a file, so the override still applies.
    pub applies: bool,
    /// The patterns that select no file, in configuration order.
    pub patterns: Vec<UnmatchedPattern>,
}

/// One `files` pattern that selects no given file.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UnmatchedPattern {
    /// The pattern as configured.
    pub pattern: String,
    /// Whether it matches a given file that the override's own `exclude` removes.
    pub excluded: bool,
}

impl ScopedConfig {
    /// The overrides with a `files` pattern that selects none of `files`, which
    /// are absolute paths. This is only evidence of a stale pattern when `files`
    /// holds every file that the project checks. `members` gives the files that a
    /// rule reads together, which count for the overrides that configure that rule.
    #[must_use]
    pub fn unmatched_overrides<'a>(
        &self,
        files: impl IntoIterator<Item = &'a Path>,
        members: impl IntoIterator<Item = (&'a str, &'a Path)>,
    ) -> Vec<UnmatchedOverride> {
        #[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
        enum Match {
            None,
            Excluded,
            Selected,
        }
        let mut matches: Vec<Vec<Match>> = self
            .overrides
            .iter()
            .map(|entry| vec![Match::None; entry.include.len()])
            .collect();
        let files = files.into_iter().map(|path| (None, path));
        let members = members.into_iter().map(|(rule, path)| (Some(rule), path));
        for (rule, path) in files.chain(members) {
            let Some(relative) = self.relative(path) else {
                continue;
            };
            for (entry, matches) in self.overrides.iter().zip(&mut matches) {
                if rule.is_some_and(|rule| !entry.rules.contains_key(rule)) {
                    continue;
                }
                let included = entry.include.matches(&relative);
                if included.is_empty() {
                    continue;
                }
                let outcome = if entry.exclude.excludes_file(path) {
                    Match::Excluded
                } else {
                    Match::Selected
                };
                for pattern in included {
                    matches[pattern] = matches[pattern].max(outcome);
                }
            }
        }
        self.base
            .overrides
            .iter()
            .zip(matches)
            .enumerate()
            .map(|(index, (entry, matches))| UnmatchedOverride {
                index,
                applies: matches.contains(&Match::Selected),
                patterns: entry
                    .files
                    .iter()
                    .zip(matches)
                    .filter(|(_, outcome)| *outcome != Match::Selected)
                    .map(|(pattern, outcome)| UnmatchedPattern {
                        pattern: pattern.clone(),
                        excluded: outcome == Match::Excluded,
                    })
                    .collect(),
            })
            .filter(|entry| !entry.patterns.is_empty())
            .collect()
    }
}
