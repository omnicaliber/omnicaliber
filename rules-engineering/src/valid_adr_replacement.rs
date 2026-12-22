//! Definition and configuration for `omnicaliber/valid-adr-replacement`.
use std::sync::Arc;

use omnicaliber_core::execution::rule_executor::PreparedProjectRelationships;
use omnicaliber_core::rule_definition::{Metadata, RuleDefinition};

#[derive(Clone, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Options {}

/// Rule ID shared by the definition and its evaluator.
pub(crate) const ID: &str = "omnicaliber/valid-adr-replacement";

pub(crate) struct Definition;
omnicaliber_core::rule_definition!(Definition);
impl RuleDefinition for Definition {
    const STABLE: bool = true;
    const GUIDANCE: Option<&'static str> =
        Some("Name one existing replacement record and avoid supersession cycles.");
    type Options = Options;
    type Prepared = PreparedProjectRelationships;
    fn metadata() -> Metadata {
        Metadata {
            id: omnicaliber_core::rule_id::RuleId::from_static(ID),
            docs: omnicaliber_core::rules::catalog::RuleDoc {
                summary: "A record declares an invalid replacement or belongs to a supersession cycle.",
                rationale: "A missing or circular replacement can leave readers without a current decision even when no document cites the old record.",
                fix: "Set the replacement field to the identifier of one other record of the declared type. Follow the chain to make sure it ends.",
                limitations: &[
                    "Configure supersession in the project inputs. Only selected Markdown records with a replacement field are checked. Use a front-matter schema to require the field for a given status.",
                    "Run a full check after deleting or renaming records. A focused check reads the project inventory but reports only declarations in selected files.",
                    "Incomplete inventory or unavailable resolution causes an execution failure.",
                ],
            },
            analysis: omnicaliber_core::rules::catalog::Analysis::MarkdownStructure,
            services: omnicaliber_core::rule_services::RuleServices::of(&[
                omnicaliber_core::rule_services::RuleService::ProjectFiles,
            ]),
            fix_safety: None,
            severity: omnicaliber_core::severity::Severity::Error,
            locality: omnicaliber_core::rules::Locality::Project,
            confidence_threshold: None,
            supports_confidence_threshold: false,
            available_in_browser: false,
            supports_comment_bodies: false,
            on_by_default: false,
            semantics: "1".into(),
        }
    }

    fn validate(_options: &mut Self::Options) -> Result<(), String> {
        Ok(())
    }
    fn prepare(_options: Self::Options) -> Result<Self::Prepared, String> {
        Ok(PreparedProjectRelationships(Arc::new(check)))
    }
}

/// Build this rule from typed settings using its registered validator.
///
/// # Errors
/// Rejects invalid settings or an unavailable execution stage.
pub fn build() -> Result<omnicaliber_core::rules::Rule, String> {
    omnicaliber_core::rule_definition::configure_typed::<Definition>(Options {})
}

fn check(
    document: &omnicaliber_core::artifacts::markdown::Document<'_>,
    project: omnicaliber_core::execution::ProjectRelationships<'_>,
    suppressions: &omnicaliber_core::finding_management::suppressions::Suppressions,
) -> omnicaliber_core::rules::CheckResult {
    use omnicaliber_core::{execution::Finding, rule_id::RuleId, rules::CheckResult};
    let mut report = CheckResult::default();
    let Some(overlay) = project.supersession else {
        report
            .errors
            .push("the project inputs declare no supersession".into());
        return report;
    };
    let message = match overlay.declaration_error(project.from) {
        Ok(None) => return report,
        Ok(Some(message)) => message,
        Err(reason) => {
            report.errors.push(reason.to_owned().into());
            return report;
        }
    };
    let Some(value) = document
        .front_matter()
        .and_then(|data| data.get(&overlay.field))
    else {
        report.errors.push(message.to_owned().into());
        return report;
    };
    if !suppressions.suppressed(document, ID, value.span.start) {
        report.findings.push(Finding {
            rule_id: RuleId::from_static(ID),
            finding_code: Some("invalid-replacement".into()),
            message: message.to_owned(),
            span: value.span.clone(),
            reference_type: None,
            structured: None,
            related: vec![],
            frequency: None,
            confidence: None,
            fix: None,
        });
    }
    report
}
