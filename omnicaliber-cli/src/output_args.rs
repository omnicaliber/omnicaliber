//! Shared finding visibility flags for CLI runners.
use omnicaliber_core::Severity;

#[derive(clap::Args)]
pub(crate) struct OutputArguments {
    /// Hide findings whose resolved severity is below this level. A view filter
    /// only: it never changes which rules run or the exit status.
    #[arg(long, value_enum, value_name = "LEVEL")]
    min_severity: Option<MinSeverity>,
    /// Show only error-severity findings; sugar for --min-severity error.
    #[arg(long, conflicts_with = "min_severity")]
    quiet: bool,
}

/// Minimum severity to display, selectable on the command line.
#[derive(Clone, Copy, Debug, clap::ValueEnum)]
enum MinSeverity {
    Info,
    Warning,
    Error,
}

impl From<MinSeverity> for Severity {
    fn from(level: MinSeverity) -> Self {
        match level {
            MinSeverity::Info => Self::Info,
            MinSeverity::Warning => Self::Warning,
            MinSeverity::Error => Self::Error,
        }
    }
}

impl OutputArguments {
    /// Lowest severity shown. `--quiet` is sugar for `--min-severity error`;
    /// absent both, the floor is `info`, so every reportable finding is shown.
    pub(crate) fn min_severity(&self) -> Severity {
        if self.quiet {
            Severity::Error
        } else {
            self.min_severity.map_or(Severity::Info, Severity::from)
        }
    }
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    #[test]
    #[allow(clippy::expect_used, reason = "test assertions")]
    fn both_commands_validate_visibility_flags_identically() {
        for prefix in [
            vec!["omnicaliber", "input.md"],
            vec![
                "omnicaliber",
                "plugins",
                "--config",
                "policy.json",
                "input.md",
            ],
        ] {
            for flags in [
                vec!["--min-severity", "invalid"],
                vec!["--quiet", "--min-severity", "info"],
                vec!["--quiet", "--min-severity", "warning"],
                vec!["--quiet", "--min-severity", "error"],
            ] {
                let args = prefix.iter().chain(&flags);
                let error = crate::Arguments::try_parse_from(args)
                    .err()
                    .expect("invalid visibility flags");
                let expected = if flags[0] == "--quiet" {
                    clap::error::ErrorKind::ArgumentConflict
                } else {
                    clap::error::ErrorKind::InvalidValue
                };
                assert_eq!(error.kind(), expected, "{flags:?}");
            }
        }
    }
}
