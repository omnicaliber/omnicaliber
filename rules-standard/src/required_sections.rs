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
    /// Require content under each matching Markdown or MDX heading.
    #[serde(default)]
    require_body: bool,
}

pub(crate) struct Definition;
omnicaliber_core::rule_definition!(Definition);
impl RuleDefinition for Definition {
    const STABLE: bool = true;
    const GUIDANCE: Option<&'static str> =
        Some("Include every required section at the configured heading level.");
    type Options = Options;
    type Prepared = PreparedHeadings;
    fn metadata() -> Metadata {
        Metadata {
            id: omnicaliber_core::rule_id::RuleId::from_static("omnicaliber/required-sections"),
            docs: omnicaliber_core::rules::catalog::RuleDoc {
                summary: "A required section is missing or lacks required content.",
                rationale: "A title and valid metadata can hide missing sections in a specification.",
                fix: "Check the heading spelling, case and level. Add content when require_body is enabled.",
                limitations: &[
                    "Allows extra and repeated sections in any order. Heading checks ignore Markdown containers. Only Markdown and MDX support require_body. Subsection content counts.",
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
            semantics: "4".into(),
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
                let mut result = CheckResult::default();
                if options.require_body {
                    match artifact.section_body_offsets() {
                        Ok(offsets) => check_bodies(
                            &options,
                            facts.headings(),
                            &offsets,
                            &mut result,
                            |start| suppressions.suppressed(source, RULE, start),
                        ),
                        Err(error) => {
                            result.errors.push(
                                format!("cannot check required section bodies: {error}").into(),
                            );
                        }
                    }
                }
                let level = options.level;
                let mut present = std::collections::HashSet::new();
                let mut candidates = std::collections::HashMap::new();
                for heading in facts.headings().iter().filter(|heading| heading.top_level) {
                    if heading.level.get() == u32::from(level) {
                        present.insert(heading.text.as_str());
                    }
                    candidates
                        .entry(heading.text.to_lowercase())
                        .and_modify(|candidate| *candidate = None)
                        .or_insert(Some(heading));
                }
                for name in &options.names {
                    if present.contains(name.as_str()) {
                        continue;
                    }
                    let (span, message) =
                        if let Some(Some(heading)) = candidates.get(&name.to_lowercase()) {
                            let omnicaliber_core::artifacts::headings::HeadingLocation::Text(span) =
                                &heading.location
                            else {
                                result.errors.push(
                                    "text heading runner requires original text evidence".into(),
                                );
                                continue;
                            };
                            (
                                span.clone(),
                                format!(
                                    "Expected H{level} section “{name}”. Found H{} “{}”.",
                                    heading.level, heading.text
                                ),
                            )
                        } else {
                            (0..0, format!("Missing required H{level} section “{name}”."))
                        };
                    if suppressions.suppressed(source, RULE, span.start) {
                        continue;
                    }
                    result.findings.push(Finding {
                        rule_id: RuleId::from_static(RULE),
                        finding_code: Some(section_code(level, name).into()),
                        reference_type: None,
                        structured: None,
                        message,
                        span,
                        related: Vec::new(),
                        frequency: None,
                        confidence: None,
                        fix: None,
                    });
                }
                result
            },
        )))
    }
}

fn section_code(level: u8, name: &str) -> String {
    use std::fmt::Write as _;
    let mut code = format!("h{level}-");
    for byte in name.bytes() {
        let _ = write!(code, "{byte:02x}");
    }
    code
}

/// Require each named section at the given level.
///
/// # Errors
/// Rejects blank or repeated names, an empty list or a level outside 1 to 6.
pub fn build(names: Vec<String>, level: u8) -> Result<omnicaliber_core::rules::Rule, String> {
    omnicaliber_core::rule_definition::configure_typed::<Definition>(Options {
        names,
        level,
        require_body: false,
    })
}

fn check_bodies(
    options: &Options,
    headings: &[omnicaliber_core::artifacts::headings::Heading],
    offsets: &[usize],
    result: &mut omnicaliber_core::rules::CheckResult,
    suppressed: impl Fn(usize) -> bool,
) {
    use omnicaliber_core::{
        artifacts::headings::HeadingLocation, execution::Finding, rule_id::RuleId,
    };
    let level = u32::from(options.level);
    let mut boundary = usize::MAX;
    for heading in headings
        .iter()
        .rev()
        .filter(|h| h.top_level && h.level.get() <= level)
    {
        let HeadingLocation::Text(span) = &heading.location else {
            result
                .errors
                .push("section bodies require text locations".into());
            return;
        };
        let end = boundary;
        boundary = span.start;
        if heading.level.get() != level || !options.names.contains(&heading.text) {
            continue;
        }
        let next = offsets.partition_point(|&offset| offset < span.end);
        if offsets.get(next).is_some_and(|&offset| offset < end) || suppressed(span.start) {
            continue;
        }
        result.findings.push(Finding {
            rule_id: RuleId::from_static("omnicaliber/required-sections"),
            finding_code: Some(
                format!("empty-{}", section_code(options.level, &heading.text)).into(),
            ),
            reference_type: None,
            structured: None,
            message: format!("Empty required H{level} section “{}”.", heading.text),
            span: span.clone(),
            related: Vec::new(),
            frequency: None,
            confidence: None,
            fix: None,
        });
    }
    result.findings.reverse();
}
