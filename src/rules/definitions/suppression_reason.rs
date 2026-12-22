//! Definition and evaluation for `omnicaliber/suppression-reason`.
use crate::execution::Finding;
use crate::finding_management::suppressions::Suppressions;
use crate::rule_definition::{Metadata, PreparedSuppressionCheck, RuleDefinition};
use crate::rule_id::RuleId;
use crate::rules::CheckResult;

const RULE: &str = "omnicaliber/suppression-reason";

#[derive(Clone, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Options {}

pub(crate) struct Definition;
crate::rule_definition!(Definition);
impl RuleDefinition for Definition {
    const STABLE: bool = true;
    const GUIDANCE: Option<&'static str> =
        Some("Give a reason after a colon in each suppression directive.");
    type Options = Options;
    type Prepared = PreparedSuppressionCheck;
    fn metadata() -> Metadata {
        Metadata {
            id: RuleId::from_static(RULE),
            docs: crate::rules::catalog::RuleDoc {
                summary: "An omnicaliber-disable directive gives no reason.",
                rationale: "A suppression is a decision not to follow a policy. The reason lets a reviewer judge that decision, and lets a later reader see when it no longer applies.",
                fix: "Fix the finding and remove the directive, or write the reason after a colon: omnicaliber-disable-line omnicaliber/no-em-dash: quoted from the source.",
                limitations: &[
                    "Checks that a reason is present, not that it is a good one.",
                    "Doesn't check directives in email bodies or in the fields of structured records. A file that has one fails this rule.",
                    "Doesn't check rules that the configuration disables or findings that a baseline accepts. Explain those in a configuration comment or in the pull request.",
                    "No directive hides this finding. To exempt files, use a path override.",
                ],
            },
            analysis: crate::rules::catalog::Analysis::SourceText,
            services: crate::rule_services::RuleServices::NONE,
            fix_safety: None,
            severity: crate::severity::Severity::Error,
            locality: crate::rules::Locality::Document,
            confidence_threshold: None,
            supports_confidence_threshold: false,
            available_in_browser: true,
            supports_comment_bodies: false,
            on_by_default: true,
            semantics: "1".into(),
        }
    }

    fn validate(_options: &mut Self::Options) -> Result<(), String> {
        Ok(())
    }
    fn prepare(_options: Self::Options) -> Result<Self::Prepared, String> {
        Ok(PreparedSuppressionCheck(check))
    }
}

fn check(suppressions: &Suppressions) -> CheckResult {
    let findings = suppressions
        .without_reason()
        .into_iter()
        .map(|span| Finding {
            rule_id: RuleId::from_static(RULE),
            finding_code: None,
            reference_type: None,
            structured: None,
            message: "This directive doesn't say why the policy isn't followed here. Add a colon and the reason after the directive and its rule IDs.".into(),
            span,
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
}
