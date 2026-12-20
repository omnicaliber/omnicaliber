//! Definition and configuration for `omnicaliber/required-sections`.
use omnicaliber_core::execution::rule_executor::PreparedHeadings;
use omnicaliber_core::rule_definition::{Metadata, RuleDefinition};

#[derive(Clone, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Options {
    /// Required heading texts, matched case-sensitively.
    #[schemars(length(min = 1))]
    names: Vec<String>,
    /// Heading level shared by all required sections.
    #[schemars(range(min = 1, max = 6))]
    level: u8,
}

pub(crate) struct Definition;
omnicaliber_core::rule_definition!(Definition);
impl RuleDefinition for Definition {
    const GUIDANCE: Option<&'static str> =
        Some("Include every required section at the configured heading level.");
    type Options = Options;
    type Prepared = PreparedHeadings;
    fn metadata() -> Metadata {
        Metadata {
            id: omnicaliber_core::rule_id::RuleId::from_static("omnicaliber/required-sections"),
            docs: omnicaliber_core::rules::catalog::RuleDoc {
                summary: "A required section heading is missing at the configured level.",
                rationale: "A title and valid metadata can hide missing sections in a specification.",
                fix: "Add the named heading or correct its spelling, case or level.",
                limitations: &[
                    "Allows extra, repeated and empty sections in any order. Markdown headings inside containers do not count.",
                ],
            },
            analysis: omnicaliber_core::rules::catalog::Analysis::Headings,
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

    fn validate(options: &mut Options) -> Result<(), String> {
        if !(1..=6).contains(&options.level) || options.names.is_empty() {
            return Err("provide at least one name and a heading level from 1 to 6".into());
        }
        let mut seen = std::collections::HashSet::new();
        for name in &mut options.names {
            *name = name.split_whitespace().collect::<Vec<_>>().join(" ");
            if name.is_empty() || !seen.insert(name.as_str()) {
                return Err("section names must be nonempty and distinct".into());
            }
        }
        Ok(())
    }

    fn prepare(options: Options) -> Result<PreparedHeadings, String> {
        use omnicaliber_core::{execution::Finding, rule_id::RuleId, rules::CheckResult};
        const RULE: &str = "omnicaliber/required-sections";
        Ok(PreparedHeadings(std::sync::Arc::new(
            move |artifact, source, suppressions| {
                let facts = match artifact.heading_facts() {
                    Ok(facts) => facts,
                    Err(error) => {
                        return CheckResult {
                            errors: vec![error.to_string().into()],
                            ..CheckResult::default()
                        };
                    }
                };
                let level = options.level;
                let present: std::collections::HashSet<_> = facts
                    .headings()
                    .iter()
                    .filter(|heading| heading.top_level && heading.level.get() == u32::from(level))
                    .map(|heading| heading.text.as_str())
                    .collect();
                let findings = options
                    .names
                    .iter()
                    .filter(|name| {
                        !present.contains(name.as_str())
                            && !suppressions.suppressed(source, RULE, 0)
                    })
                    .map(|name| Finding {
                        rule_id: RuleId::from_static(RULE),
                        finding_code: None,
                        reference_type: None,
                        structured: None,
                        message: format!("Missing required H{level} section “{name}”."),
                        span: 0..0,
                        related: Vec::new(),
                        frequency: None,
                        confidence: None,
                        fix: None,
                    })
                    .collect();
                CheckResult {
                    findings,
                    ..CheckResult::default()
                }
            },
        )))
    }
}

/// Require each named section at the given level.
///
/// # Errors
/// Rejects blank or repeated names, an empty list or a level outside 1 to 6.
pub fn build(names: Vec<String>, level: u8) -> Result<omnicaliber_core::rules::Rule, String> {
    omnicaliber_core::rule_definition::configure_typed::<Definition>(Options { names, level })
}
