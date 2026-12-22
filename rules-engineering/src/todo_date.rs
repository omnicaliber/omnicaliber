//! Definition and configuration for `omnicaliber/todo-date`.
use std::sync::Arc;

use omnicaliber_core::execution::rule_executor::PreparedSourceFile;
use omnicaliber_core::rule_definition::{Metadata, RuleDefinition, SourceRequirements};

use crate::evaluation::todo::Day;

#[derive(Clone, Default, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Options {
    /// Evaluate as if today were this `YYYY-MM-DD` date, so replays and tests
    /// are reproducible. Default: the current UTC date when each file is checked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub today: Option<String>,
}

pub(crate) struct Definition;
omnicaliber_core::rule_definition!(Definition);
impl RuleDefinition for Definition {
    const STABLE: bool = true;
    const SOURCE_REQUIREMENTS: SourceRequirements = SourceRequirements::Comments;
    const GUIDANCE: Option<&'static str> = Some(
        "Complete due tasks and remove their markers, or set a future YYYY-MM-DD date and explain the change.",
    );
    type Options = Options;
    type Prepared = PreparedSourceFile;
    fn metadata() -> Metadata {
        Metadata {
            id: omnicaliber_core::rule_id::RuleId::from_static("omnicaliber/todo-date"),
            docs: omnicaliber_core::rules::catalog::RuleDoc {
                summary: "A TODO, FIXME, or HACK comment tagged with a date, such as `TODO(2027-03-01)`, is due: the date is today or earlier. A date-shaped tag that isn't a calendar date is also reported.",
                rationale: "A dated TODO records a deadline, such as the end of a deprecation window, that passes silently unless something checks it.",
                fix: "Do the TODO and delete the comment, or set a new date with the reason it moved.",
                limitations: &[
                    "Dates are `YYYY-MM-DD` in the tag directly after the marker and compare with the current UTC date. Set `today` to pin the date for reproducible runs.",
                    "The rule is opt-in and reports warnings, so a passing date doesn't fail unrelated checks unless a policy raises its severity.",
                    "Only comments are read, as for `omnicaliber/todo-issue`.",
                ],
            },
            analysis: omnicaliber_core::rules::catalog::Analysis::LinkedSource,
            services: omnicaliber_core::rule_services::RuleServices::NONE,
            fix_safety: None,
            severity: omnicaliber_core::severity::Severity::Warning,
            locality: omnicaliber_core::rules::Locality::Document,
            confidence_threshold: None,
            supports_confidence_threshold: false,
            available_in_browser: true,
            supports_comment_bodies: false,
            on_by_default: false,
            semantics: "1".into(),
        }
    }

    fn validate(options: &mut Self::Options) -> Result<(), String> {
        match &options.today {
            Some(today) if Day::parse(today).is_none() => Err(format!(
                "today: `{today}` is not a YYYY-MM-DD calendar date"
            )),
            _ => Ok(()),
        }
    }
    fn prepare(options: Self::Options) -> Result<Self::Prepared, String> {
        let today = options
            .today
            .as_deref()
            .map(|today| Day::parse(today).ok_or("options were not validated"))
            .transpose()?;
        Ok(PreparedSourceFile(Arc::new(move |file, suppressions| {
            let today =
                today.unwrap_or_else(|| Day::of(omnicaliber_core::runtime_time::system_time_now()));
            crate::evaluation::todo_date::check(file, today, suppressions)
        })))
    }
}

/// Build this rule from typed settings using its registered validator.
///
/// # Errors
/// Rejects a `today` that isn't a calendar date.
pub fn build(today: Option<String>) -> Result<omnicaliber_core::rules::Rule, String> {
    omnicaliber_core::rule_definition::configure_typed::<Definition>(Options { today })
}
