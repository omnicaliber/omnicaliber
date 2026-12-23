//! The files that a worker rule reads together (ADR 0064).
//!
//! A pattern here also answers whether it can match anything below a directory. The
//! host then lists only those directories, and one that it can't list makes a set
//! incomplete only when a member could be there.
// Cargo-pup 0.1.9 allowlists require ungrouped imports.

use super::Exclusions;
use super::compile_pattern;
use super::plugins::FileSet;
use globset::GlobBuilder;
use globset::GlobMatcher;
use std::path::Path;

/// Directories that version control owns. A Git worktree has a `.git` file instead.
pub const VERSION_CONTROL: [&str; 5] = [".git", ".hg", ".jj", ".sl", ".svn"];

/// One configured set with its patterns compiled.
#[derive(Clone, Debug)]
pub(crate) struct CompiledSet {
    pub(crate) patterns: Vec<SetPattern>,
    pub(crate) exclude: Exclusions,
}

impl CompiledSet {
    pub(crate) fn new(set: &FileSet, root: &Path) -> Result<Self, String> {
        if set.files.is_empty() && set.optional_files.is_empty() {
            return Err("files and optional_files must not both be empty".into());
        }
        Ok(Self {
            patterns: set
                .files
                .iter()
                .map(|pattern| SetPattern::new(pattern, true))
                .chain(
                    set.optional_files
                        .iter()
                        .map(|pattern| SetPattern::new(pattern, false)),
                )
                .collect::<Result<_, _>>()?,
            exclude: Exclusions::new(&set.exclude, root)?,
        })
    }
}

/// One inclusion pattern of a set.
#[derive(Clone, Debug)]
pub(crate) struct SetPattern {
    pub(crate) text: String,
    pub(crate) required: bool,
    matcher: GlobMatcher,
    steps: Vec<Step>,
}

/// What one component of a pattern matches.
#[derive(Clone, Debug)]
enum Step {
    /// `**`: any number of directories.
    Directories,
    Name(GlobMatcher),
    /// A component with a `/` inside its braces, and everything after it. It counts as
    /// able to match any path.
    Anything,
}

impl SetPattern {
    fn new(pattern: &str, required: bool) -> Result<Self, String> {
        // `globset` would match a literal `!`, so a negation written for another tool
        // would otherwise match nothing.
        if pattern.starts_with('!') {
            return Err(format!(
                "negated patterns are not supported: {pattern:?}; use the set's exclude"
            ));
        }
        let mut steps = Vec::new();
        for component in components(pattern) {
            let step = if component == "**" {
                Step::Directories
            } else if component.contains('/') {
                steps.push(Step::Anything);
                break;
            } else {
                Step::Name(
                    GlobBuilder::new(component)
                        .literal_separator(true)
                        .backslash_escape(false)
                        .build()
                        .map_err(|error| error.to_string())?
                        .compile_matcher(),
                )
            };
            steps.push(step);
        }
        Ok(Self {
            text: pattern.to_owned(),
            required,
            matcher: compile_pattern(pattern)?.compile_matcher(),
            steps,
        })
    }

    /// Whether the pattern names one path, so that it matches an ignored file too.
    pub(crate) fn literal(&self) -> bool {
        !self.text.contains(['*', '?', '[', '{'])
    }

    /// Whether the pattern matches this path, relative to the configuration's directory.
    pub(crate) fn matches(&self, path: &Path) -> bool {
        self.matcher.is_match(path)
    }

    /// Whether the pattern could match a path below this relative directory.
    pub(crate) fn reaches_below(&self, directory: &Path) -> bool {
        // Each position is a step that the next component could match.
        let mut positions = self.skip_directories(vec![0]);
        for name in directory {
            let mut next = Vec::new();
            for position in positions {
                match self.steps.get(position) {
                    Some(Step::Anything) => return true,
                    Some(Step::Directories) => next.push(position),
                    Some(Step::Name(glob)) if glob.is_match(name) => next.push(position + 1),
                    Some(Step::Name(_)) | None => {}
                }
            }
            positions = self.skip_directories(next);
        }
        positions
            .iter()
            .any(|position| *position < self.steps.len())
    }

    /// Add the positions after each `**`, which can match no directory at all.
    fn skip_directories(&self, mut positions: Vec<usize>) -> Vec<usize> {
        let mut index = 0;
        while let Some(&position) = positions.get(index) {
            if matches!(self.steps.get(position), Some(Step::Directories))
                && !positions.contains(&(position + 1))
            {
                positions.push(position + 1);
            }
            index += 1;
        }
        positions.sort_unstable();
        positions.dedup();
        positions
    }
}

/// Split a pattern at each `/` that isn't inside braces or brackets.
fn components(pattern: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0;
    let mut depth = 0_usize;
    for (index, character) in pattern.char_indices() {
        match character {
            '{' | '[' => depth += 1,
            '}' | ']' => depth = depth.saturating_sub(1),
            '/' if depth == 0 => {
                parts.push(&pattern[start..index]);
                start = index + 1;
            }
            _ => {}
        }
    }
    parts.push(&pattern[start..]);
    parts
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "test fixtures")]
mod tests {
    use super::*;

    #[test]
    fn a_pattern_reaches_only_directories_that_can_hold_a_match() {
        let reaches = |pattern: &str, directory: &str| {
            SetPattern::new(pattern, true)
                .unwrap()
                .reaches_below(Path::new(directory))
        };
        for (pattern, directory, expected) in [
            ("*.yml", "", true),
            ("*.yml", "docs", false),
            ("src/*.ts", "src", true),
            ("src/*.ts", "src/nested", false),
            ("src/**/*.ts", "src/nested/deeper", true),
            ("src/**/*.ts", "docs", false),
            ("src/**", "src", true),
            ("**/flags.json", "a/b", true),
            ("pack*/src/*.ts", "packages", true),
            ("pack*/src/*.ts", "packages/src", true),
            ("pack*/src/*.ts", "packages/test", false),
            ("{a,b}/*.ts", "b", true),
            ("{a,b}/*.ts", "c", false),
            // Braces that span directories are taken to reach everything.
            ("x/{a/b,c}/*.ts", "x/z", true),
            ("x/{a/b,c}/*.ts", "y", false),
            ("config/flags.json", "config", true),
            ("config/flags.json", "config/flags.json", false),
        ] {
            assert_eq!(
                reaches(pattern, directory),
                expected,
                "{pattern} {directory}"
            );
        }
    }
}
