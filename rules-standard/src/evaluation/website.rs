//! Image alternative judgments over captured website records.
use super::image_alt;
use omnicaliber_core::{
    artifacts::{
        evidence::{ArtifactRef, Snapshot},
        text::TextSource,
        website::Document,
    },
    decisions::{DecisionOutcome, OpenRouter},
    execution::{Finding, RelatedLocation},
    visual::Image,
};
pub(crate) async fn evaluate(
    document: &Document,
    provider: Option<&OpenRouter>,
) -> omnicaliber_core::rules::CheckResult {
    let mut result = omnicaliber_core::rules::CheckResult::default();
    result
        .errors
        .extend(document.errors().iter().cloned().map(Into::into));
    for record in document.records() {
        if record.status == "omitted" {
            continue;
        }
        let outcome = async {
            if record.status != "ready" {
                return Err(record
                    .reason
                    .clone()
                    .unwrap_or_else(|| "image capture incomplete".into()));
            }
            let alt = record
                .alt
                .as_deref()
                .ok_or("missing captured alternative")?;
            let context = record
                .context
                .as_ref()
                .ok_or("missing captured page context")?;
            let path = record.image.as_deref().ok_or("missing image locator")?;
            let png = document.pixels(path)?;
            let snapshot = Snapshot::new(png);
            let image = Image::from_png(png.to_vec())?;
            let provider = provider
                .ok_or("omnicaliber/image-alt-decision-model requires a decision-model provider")?;
            let judgment = image_alt::check(&image, alt, context, provider)
                .await
                .map_err(|error| error.to_string())?;
            Ok::<_, String>((path, snapshot, judgment))
        }
        .await;
        match outcome {
            Ok((_, _, DecisionOutcome::Planned)) => {}
            Ok((path, snapshot, DecisionOutcome::Evaluated(judgment))) => {
                let detail = format!(
                    "assessable {:.2}, mismatch {:.2}; prepared PNG {}",
                    judgment.assessable,
                    judgment.mismatch,
                    judgment.image.snapshot.digest()
                );
                match judgment.status() {
                        "inconclusive" => result.errors.push(omnicaliber_core::execution::ExecutionError::inconclusive(
                            format!("omnicaliber/image-alt-decision-model: img[{}] needs human review", record.index),
                            0..document.source().len(),
                            detail,
                        )),
                        "mismatch" => result.findings.push(Finding {
                            rule_id: omnicaliber_core::rule_id::RuleId::from_static("omnicaliber/image-alt-decision-model"), finding_code: Some("unrelated-alt".into()), reference_type: None, structured: None,
                            message: format!("Image {}: alt text appears unrelated to the displayed image or its function ({detail}).", record.index),
                            span: 0..document.source().len(),
                            related: vec![RelatedLocation::CrossArtifact { artifact: ArtifactRef { project: "website-capture".into(), path: path.into(), revision: snapshot.digest().into() }, anchor: None }],
                            frequency: None, confidence: Some(judgment.mismatch), fix: None,
                        }),
                        _ => {},
                    }
            }
            Err(error) => {
                result.errors.push(
                    format!(
                        "omnicaliber/image-alt-decision-model: img[{}]: {error}",
                        record.index
                    )
                    .into(),
                );
            }
        }
    }
    result
}
