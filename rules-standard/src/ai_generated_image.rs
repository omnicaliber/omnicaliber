//! Definition and configuration for `omnicaliber/ai-generated-image`.
use omnicaliber_core::execution::rule_executor::PreparedImagePixels;
use omnicaliber_core::rule_definition::{Metadata, RuleDefinition};

#[derive(Clone, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Options {}

pub(crate) struct Definition;
omnicaliber_core::rule_definition!(Definition);
impl RuleDefinition for Definition {
    const STABLE: bool = true;
    const GUIDANCE: Option<&'static str> = Some("Verify the origin of the PNG before publication.");
    type Options = Options;
    type Prepared = PreparedImagePixels;
    fn metadata() -> Metadata {
        Metadata {
            id: omnicaliber_core::rule_id::RuleId::from_static("omnicaliber/ai-generated-image"),
            docs: omnicaliber_core::rules::catalog::RuleDoc {
                summary: "Pangram estimates whether AI generated or edited a PNG.",
                rationale: "A publication policy may require a reviewer to check how contributors created the work.",
                fix: "Ask the contributor for source material. A detector score cannot establish authorship.",
                limitations: &[
                    "Requires the Pangram provider and a budget. Detection can misclassify human work.",
                ],
            },
            analysis: omnicaliber_core::rules::catalog::Analysis::ImagePixels,
            services: omnicaliber_core::rule_services::RuleServices::of(&[
                omnicaliber_core::rule_services::RuleService::DecisionModel,
            ]),
            fix_safety: None,
            severity: omnicaliber_core::severity::Severity::Warning,
            locality: omnicaliber_core::rules::Locality::Document,
            confidence_threshold: Some(0.95),
            supports_confidence_threshold: true,
            available_in_browser: false,
            supports_comment_bodies: false,
            on_by_default: false,
            semantics: "1".into(),
        }
    }

    fn validate(_options: &mut Self::Options) -> Result<(), String> {
        Ok(())
    }
    #[cfg(target_arch = "wasm32")]
    fn prepare(_options: Self::Options) -> Result<Self::Prepared, String> {
        Err("Pangram requires a native host".into())
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn prepare(_options: Self::Options) -> Result<Self::Prepared, String> {
        Ok(PreparedImagePixels(std::sync::Arc::new(
            |image, provider| {
                Box::pin(async move {
                    use omnicaliber_core::{
                        decisions::{DecisionOutcome, DetectionInput},
                        visual::VisualFinding,
                    };
                    let provider = provider.ok_or("Pangram requires a provider")?;
                    let result = provider
                        .detect_ai(ID, DetectionInput::Png(image.png()))
                        .await?;
                    let DecisionOutcome::Evaluated(value) = result else {
                        return Ok(DecisionOutcome::Planned);
                    };
                    let probability = value
                        .image_likelihood
                        .ok_or("missing Pangram image score")?;
                    let version = value.version;
                    Ok(DecisionOutcome::Evaluated(vec![VisualFinding {
                        snapshot: omnicaliber_core::artifacts::evidence::Snapshot::new(image.png()),
                        rule_id: omnicaliber_core::rule_id::RuleId::from_static(ID),
                        finding_code: "ai-generated-image",
                        description: format!(
                            "{version} estimated AI generation or editing. Verify the image source."
                        ),
                        probability,
                        bounds: omnicaliber_core::artifacts::image::BoundingBox {
                            x: 0,
                            y: 0,
                            width: image.dimensions().0,
                            height: image.dimensions().1,
                        },
                    }]))
                })
            },
        )))
    }
}

#[cfg(not(target_arch = "wasm32"))]
const ID: &str = "omnicaliber/ai-generated-image";
