//! Runtime contracts exercised by declarations unknown to the shipped catalog.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
use super::rule_executor::{
    PreparedAsyncMarkdown, PreparedImagePixels, PreparedProse as ProseStage,
};
use crate::{
    artifacts::markdown::Document,
    artifacts::{
        prose::{Occurrence, ProseView},
        text::ProseArtifact,
    },
    decisions::OpenRouter,
    finding_management::suppressions::Suppressions,
    rule_definition::{Descriptor, Metadata, ProseCheck, Registry, RuleDefinition},
    rule_id::RuleId,
    rule_services::{RuleService, RuleServices},
    rules::{
        CheckResult, Locality,
        catalog::{Analysis, RuleDoc},
    },
    severity::Severity,
};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

#[derive(Clone, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct Options {
    #[serde(default)]
    fail: bool,
}

fn metadata(id: &'static str, analysis: Analysis) -> Metadata {
    Metadata {
        id: RuleId::from_static(id),
        analysis,
        services: RuleServices::NONE,
        severity: Severity::Warning,
        locality: Locality::Document,
        fix_safety: None,
        confidence_threshold: None,
        supports_confidence_threshold: false,
        available_in_browser: true,
        supports_comment_bodies: true,
        on_by_default: false,
        semantics: "test-v1".into(),
        docs: RuleDoc {
            summary: "Report the input.",
            rationale: "Verify dispatch and evidence.",
            fix: "Review the input.",
            limitations: &[],
        },
    }
}

struct CustomProse;
struct PreparedProse(Options);
impl RuleDefinition for CustomProse {
    type Options = Options;
    type Prepared = ProseStage;
    fn metadata() -> Metadata {
        metadata("test/custom-prose", Analysis::Prose)
    }
    fn validate(_: &mut Options) -> Result<(), String> {
        Ok(())
    }
    fn prepare(options: Options) -> Result<ProseStage, String> {
        Ok(ProseStage(Arc::new(PreparedProse(options))))
    }
}
impl ProseCheck for PreparedProse {
    fn evaluate(
        &self,
        document: &dyn ProseArtifact,
        _: &ProseView,
        _: &[Occurrence],
        _: &Suppressions,
    ) -> CheckResult {
        CheckResult {
            findings: vec![super::Finding {
                rule_id: RuleId::from_static("test/custom-prose"),
                finding_code: None,
                reference_type: None,
                structured: None,
                span: 0..document.source().len(),
                message: "Retained finding".into(),
                related: vec![],
                frequency: None,
                confidence: None,
                fix: None,
            }],
            errors: if self.0.fail {
                vec!["another independent target failed".into()]
            } else {
                vec![]
            },
            ..CheckResult::default()
        }
    }
}

#[test]
fn custom_rule_dispatch_retains_findings_beside_evaluation_failure() {
    let registry = Registry::new([Descriptor::of::<CustomProse>()]).unwrap();
    let rule = registry
        .configure("test/custom-prose", serde_json::json!({"fail": true}))
        .unwrap();
    let report = super::lint_document_sync(&Document::parse("Evidence"), &[rule]);
    assert_eq!(report.completion(), super::run_results::Completion::Partial);
    assert_eq!(report.artifacts()[0].findings().len(), 1);
    assert_eq!(
        report.artifacts()[0].findings()[0].rule_id,
        "test/custom-prose"
    );
    assert_eq!(
        report.artifacts()[0].findings()[0].severity(),
        Severity::Warning
    );
    assert!(!report.artifacts()[0].failures().is_empty());
}

#[tokio::test]
async fn one_prepared_rule_keeps_concurrent_artifact_evidence_separate() {
    let registry = Registry::new([Descriptor::of::<CustomProse>()]).unwrap();
    let rule = registry
        .configure("test/custom-prose", serde_json::json!({}))
        .unwrap();
    let left = Document::parse("left evidence");
    let right = Document::parse("right evidence");
    let rules = [rule];
    let (left, right) = tokio::join!(
        crate::semantic::lint_prose_async(&left, &rules, None),
        crate::semantic::lint_prose_async(&right, &rules, None)
    );
    assert_eq!(left.completion(), super::run_results::Completion::Complete);
    assert_eq!(right.completion(), super::run_results::Completion::Complete);
    assert_eq!(
        left.artifacts()[0].findings()[0].primary().excerpt,
        "left evidence"
    );
    assert_eq!(
        right.artifacts()[0].findings()[0].primary().excerpt,
        "right evidence"
    );
}

static PIXEL_CALLS: AtomicUsize = AtomicUsize::new(0);
struct CustomPixels;
impl RuleDefinition for CustomPixels {
    type Options = Options;
    type Prepared = PreparedImagePixels;
    fn metadata() -> Metadata {
        metadata("test/custom-pixels", Analysis::ImagePixels)
    }
    fn validate(_: &mut Options) -> Result<(), String> {
        Ok(())
    }
    fn prepare(_: Options) -> Result<PreparedImagePixels, String> {
        Ok(PreparedImagePixels(Arc::new(|_, _| {
            Box::pin(async {
                PIXEL_CALLS.fetch_add(1, Ordering::Relaxed);
                Ok(crate::decisions::DecisionOutcome::Evaluated(Vec::new()))
            })
        })))
    }
}
struct NoOcr;
impl crate::ocr::OcrBackend for NoOcr {
    fn recognize(&self, _: &[u8], _: &str) -> Result<crate::artifacts::image::Document, String> {
        panic!("a pixel-only rule must not request OCR")
    }
}

#[tokio::test]
async fn a_new_pixel_rule_dispatches_without_ocr_or_model_requirements() {
    let registry = Registry::new([Descriptor::of::<CustomPixels>()]).unwrap();
    let rule = registry
        .configure("test/custom-pixels", serde_json::json!({}))
        .unwrap();
    let png = resvg::tiny_skia::Pixmap::new(2, 2)
        .unwrap()
        .encode_png()
        .unwrap();
    let report = super::lint_image(png, &[rule], Some((&NoOcr, "eng")), None).await;
    assert_eq!(
        report.completion(),
        super::run_results::Completion::Complete
    );
    assert_eq!(report.artifacts()[0].completed(), &["test/custom-pixels"]);
    assert_eq!(PIXEL_CALLS.load(Ordering::Relaxed), 1);
}

#[test]
fn normalized_options_change_report_evaluation_identity() {
    let registry = Registry::new([Descriptor::of::<CustomProse>()]).unwrap();
    let clean = registry
        .configure("test/custom-prose", serde_json::json!({}))
        .unwrap();
    let explicit_default = registry
        .configure("test/custom-prose", serde_json::json!({"fail": false}))
        .unwrap();
    let failing = registry
        .configure("test/custom-prose", serde_json::json!({"fail": true}))
        .unwrap();
    let document = Document::parse("Evidence");
    let first = super::lint_document_sync(&document, &[clean]);
    let equivalent = super::lint_document_sync(&document, &[explicit_default]);
    let changed = super::lint_document_sync(&document, &[failing]);
    assert!(
        first.artifacts()[0].evaluation_identities()["test/custom-prose"]
            .starts_with("rule-definition-v2:")
    );
    assert_eq!(
        first.artifacts()[0].evaluation_identities(),
        equivalent.artifacts()[0].evaluation_identities()
    );
    assert_ne!(
        first.artifacts()[0].evaluation_identities(),
        changed.artifacts()[0].evaluation_identities()
    );
}

struct IndependentProse;
impl RuleDefinition for IndependentProse {
    type Options = Options;
    type Prepared = ProseStage;
    fn metadata() -> Metadata {
        metadata("test/independent", Analysis::Prose)
    }
    fn validate(_: &mut Options) -> Result<(), String> {
        Ok(())
    }
    fn prepare(_: Options) -> Result<ProseStage, String> {
        Ok(ProseStage(Arc::new(IndependentCheck)))
    }
}
struct IndependentCheck;
impl ProseCheck for IndependentCheck {
    fn evaluate(
        &self,
        _: &dyn ProseArtifact,
        _: &ProseView,
        _: &[Occurrence],
        _: &Suppressions,
    ) -> CheckResult {
        CheckResult::default()
    }
}

#[test]
fn one_failure_does_not_mark_an_independent_check_incomplete() {
    let registry = Registry::new([
        Descriptor::of::<CustomProse>(),
        Descriptor::of::<IndependentProse>(),
    ])
    .unwrap();
    let failing = registry
        .configure("test/custom-prose", serde_json::json!({"fail": true}))
        .unwrap();
    let independent = registry
        .configure("test/independent", serde_json::json!({}))
        .unwrap();
    let report = super::lint_document_sync(&Document::parse("Evidence"), &[failing, independent]);
    assert_eq!(report.artifacts()[0].completed(), &["test/independent"]);
    assert_eq!(report.artifacts()[0].findings().len(), 1);
}

struct MismatchedProse;
impl RuleDefinition for MismatchedProse {
    type Options = Options;
    type Prepared = ProseStage;
    fn metadata() -> Metadata {
        metadata("test/mismatched", Analysis::Prose)
    }
    fn validate(_: &mut Options) -> Result<(), String> {
        Ok(())
    }
    fn prepare(options: Options) -> Result<ProseStage, String> {
        Ok(ProseStage(Arc::new(PreparedProse(options))))
    }
}

#[test]
fn evaluator_cannot_report_under_another_registered_identity() {
    let registry = Registry::new([Descriptor::of::<MismatchedProse>()]).unwrap();
    let rule = registry
        .configure("test/mismatched", serde_json::json!({}))
        .unwrap();
    let report = super::lint_document_sync(&Document::parse("Evidence"), &[rule]);
    assert_eq!(report.completion(), super::run_results::Completion::Partial);
    assert!(report.artifacts()[0].findings().is_empty());
    assert!(
        report.artifacts()[0]
            .failures()
            .iter()
            .any(|failure| failure.message.contains("another rule"))
    );
}

#[test]
fn incomplete_checks_leave_suppression_finalization_unjudged() {
    let registry = Registry::new(
        crate::rules::suite()
            .into_iter()
            .chain([Descriptor::of::<CustomProse>()]),
    )
    .unwrap();
    let failing = registry
        .configure("test/custom-prose", serde_json::json!({"fail": true}))
        .unwrap();
    let finalizer = registry
        .configure("omnicaliber/unused-suppression", serde_json::json!({}))
        .unwrap();
    let report = super::lint_document_sync(&Document::parse("Evidence"), &[failing, finalizer]);
    assert_eq!(report.completion(), super::run_results::Completion::Partial);
    assert_eq!(report.artifacts()[0].completed(), [""; 0]);
    assert_eq!(report.artifacts()[0].findings().len(), 1);
    assert!(
        report.artifacts()[0]
            .failures()
            .iter()
            .any(|failure| failure.subject.as_str() == "omnicaliber/unused-suppression")
    );
}

struct ModelPixels;
impl RuleDefinition for ModelPixels {
    type Options = Options;
    type Prepared = PreparedImagePixels;
    fn metadata() -> Metadata {
        let mut value = metadata("test/model-pixels", Analysis::ImagePixels);
        value.services = RuleServices::of(&[RuleService::DecisionModel]);
        value
    }
    fn validate(_: &mut Options) -> Result<(), String> {
        Ok(())
    }
    fn prepare(_: Options) -> Result<PreparedImagePixels, String> {
        Ok(PreparedImagePixels(Arc::new(|_, _| {
            Box::pin(async { panic!("missing provider must fail before evaluation") })
        })))
    }
}

#[tokio::test]
async fn missing_model_capability_fails_before_image_decoding_or_ocr() {
    let registry = Registry::new([Descriptor::of::<ModelPixels>()]).unwrap();
    let rule = registry
        .configure("test/model-pixels", serde_json::json!({}))
        .unwrap();
    let report =
        super::lint_image(b"not a PNG".to_vec(), &[rule], Some((&NoOcr, "eng")), None).await;
    assert_eq!(report.completion(), super::run_results::Completion::Partial);
    assert!(
        report.artifacts()[0]
            .failures()
            .iter()
            .all(|failure| failure.message.contains("provider"))
    );
}

#[test]
fn sdk_baseline_identity_uses_normalized_definition_options() {
    let registry = Registry::new([Descriptor::of::<CustomProse>()]).unwrap();
    let finish = |options: serde_json::Value| {
        let request = serde_json::json!({
            "path": "sample.md",
            "source": "Evidence.",
            "checks": [],
            "builtin_rules": {"test/custom-prose": options}
        });
        super::sdk::finish_json_with_registry(&registry, &request.to_string(), None, false).unwrap()
    };
    assert_eq!(
        finish(serde_json::json!({})),
        finish(serde_json::json!({"fail": false}))
    );
    assert_ne!(
        finish(serde_json::json!({})),
        finish(serde_json::json!({"fail": true}))
    );
    // Rust evaluates configured definitions; SDKs do not resend their findings.
    let clean: serde_json::Value = serde_json::from_str(&finish(serde_json::json!({}))).unwrap();
    let artifact = &clean["report"]["artifacts"][0];
    assert_eq!(
        artifact["completed"],
        serde_json::json!(["test/custom-prose"])
    );
    assert_eq!(artifact["findings"][0]["message"], "Retained finding");
    assert_eq!(artifact["findings"][0]["producer"]["runner"], "builtin");
    let failed: serde_json::Value =
        serde_json::from_str(&finish(serde_json::json!({"fail": true}))).unwrap();
    assert_eq!(failed["report"]["completion"], "partial");
    assert_eq!(
        failed["report"]["artifacts"][0]["findings"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let duplicate = serde_json::json!({
        "path": "sample.md",
        "source": "Evidence.",
        "checks": [{"id": "test/custom-prose", "findings": [], "failures": []}],
        "builtin_rules": {"test/custom-prose": {}}
    });
    assert!(
        super::sdk::finish_json_with_registry(&registry, &duplicate.to_string(), None, false)
            .is_err()
    );
}

struct RejectedEvidence;
struct RejectedCheck(bool);
impl RuleDefinition for RejectedEvidence {
    type Options = Options;
    type Prepared = ProseStage;
    fn metadata() -> Metadata {
        metadata("test/rejected", Analysis::Prose)
    }
    fn validate(_: &mut Options) -> Result<(), String> {
        Ok(())
    }
    fn prepare(options: Options) -> Result<ProseStage, String> {
        Ok(ProseStage(Arc::new(RejectedCheck(options.fail))))
    }
}
impl ProseCheck for RejectedCheck {
    fn evaluate(
        &self,
        document: &dyn ProseArtifact,
        prose: &ProseView,
        occurrences: &[Occurrence],
        suppressions: &Suppressions,
    ) -> CheckResult {
        let mut result = PreparedProse(Options { fail: false }).evaluate(
            document,
            prose,
            occurrences,
            suppressions,
        );
        result.findings[0].rule_id = RuleId::from_static("test/rejected");
        let start = document.source().find("Evidence").unwrap();
        result.findings[0].span = start..start + "Evidence".len();
        let mut invalid = result.findings[0].clone();
        if self.0 {
            invalid.span = document.source().len()..document.source().len() + 1;
        } else {
            invalid.rule_id = RuleId::from_static("test/another-rule");
        }
        result.findings.push(invalid);
        result
    }
}

#[tokio::test]
async fn rejected_output_leaves_suppression_directives_unjudged() {
    let registry = Registry::new(
        crate::rules::suite()
            .into_iter()
            .chain([Descriptor::of::<RejectedEvidence>()]),
    )
    .unwrap();
    let document = Document::parse("<!-- omnicaliber-disable test/rejected -->\nEvidence.");
    for invalid_span in [false, true] {
        let rules = [
            registry
                .configure("test/rejected", serde_json::json!({"fail": invalid_span}))
                .unwrap(),
            registry
                .configure("omnicaliber/unused-suppression", serde_json::json!({}))
                .unwrap(),
        ];
        let html = crate::artifacts::html::Document::parse(
            "<!-- omnicaliber-disable test/rejected -->\nEvidence.",
        )
        .unwrap();
        let email = crate::artifacts::email::Document::parse(
            "Content-Type: text/html\r\n\r\n<!-- omnicaliber-disable test/rejected -->\nEvidence.",
        )
        .unwrap();
        let svg = crate::artifacts::svg::Document::parse(
            "<svg xmlns=\"http://www.w3.org/2000/svg\"><!-- omnicaliber-disable test/rejected --><text>Evidence.</text></svg>",
        )
        .unwrap();
        let reports = [
            super::lint_html(&html, &rules),
            super::lint_email(&email, &rules),
            super::lint_svg(&svg, &rules, None).await,
            super::lint_document_sync(&document, &rules),
            super::lint_prose_sync(&document, &rules),
            crate::semantic::lint_async(
                &document,
                &rules,
                crate::execution::Services::new(None),
                &crate::cancellation::Cancellation::default(),
            )
            .await,
            crate::semantic::lint_prose_async(&document, &rules, None).await,
        ];
        for report in reports {
            let artifact = &report.artifacts()[0];
            assert_eq!(report.completion(), super::run_results::Completion::Partial);
            assert_eq!(artifact.findings().len(), 1);
            assert_eq!(artifact.findings()[0].rule_id, "test/rejected");
            assert_eq!(artifact.completed(), [""; 0]);
            assert!(
                artifact
                    .failures()
                    .iter()
                    .any(|failure| failure.subject.as_str() == "omnicaliber/unused-suppression")
            );
        }
    }
}

/// Fails on 3-pixel-wide images and passes others.
struct FussyPixels;
impl RuleDefinition for FussyPixels {
    type Options = Options;
    type Prepared = PreparedImagePixels;
    fn metadata() -> Metadata {
        metadata("test/fussy-pixels", Analysis::ImagePixels)
    }
    fn validate(_: &mut Options) -> Result<(), String> {
        Ok(())
    }
    fn prepare(_: Options) -> Result<PreparedImagePixels, String> {
        Ok(PreparedImagePixels(Arc::new(|image, _| {
            let wide = image.dimensions().0 == 3;
            Box::pin(async move {
                if wide {
                    Err("pixel model timed out".to_owned().into())
                } else {
                    Ok(crate::decisions::DecisionOutcome::Evaluated(Vec::new()))
                }
            })
        })))
    }
}

/// Reads every image as one word, except images whose bytes equal `fails`.
struct OneWordOcr {
    fails: Vec<u8>,
}
impl crate::ocr::OcrBackend for OneWordOcr {
    fn recognize(
        &self,
        bytes: &[u8],
        _: &str,
    ) -> Result<crate::artifacts::image::Document, String> {
        if bytes == self.fails.as_slice() {
            return Err("recognition failed".into());
        }
        let recognition: crate::artifacts::image::Recognition = serde_json::from_value(
            serde_json::json!({
                "width": 2, "height": 2,
                "words": [{"text": "word", "bounds": {"x": 0, "y": 0, "width": 2, "height": 2}, "confidence": null, "line": 0}],
            }),
        )
        .map_err(|error| error.to_string())?;
        crate::artifacts::image::Document::from_recognition(recognition)
    }
}

fn failed_rules(artifact: &super::run_results::ArtifactReport) -> Vec<&str> {
    artifact
        .failures()
        .iter()
        .filter_map(super::run_results::Failure::rule_id)
        .map(RuleId::as_str)
        .collect()
}

fn png(width: u32) -> Vec<u8> {
    resvg::tiny_skia::Pixmap::new(width, 2)
        .and_then(|pixmap| pixmap.encode_png().ok())
        .unwrap_or_default()
}

/// Pixel and OCR rules share one artifact over extracted images; a failure on
/// one image fails only the rule it belongs to, and the other keeps its
/// findings and completion.
#[tokio::test]
async fn shared_extraction_attributes_each_failure_to_its_own_rule() {
    use crate::image_extraction::{Candidate, Coverage, Extraction, Location};
    let registry = Registry::new([
        Descriptor::of::<FussyPixels>(),
        Descriptor::of::<CustomProse>(),
    ])
    .unwrap();
    let rules = [
        registry
            .configure("test/fussy-pixels", serde_json::json!({}))
            .unwrap(),
        registry
            .configure("test/custom-prose", serde_json::json!({}))
            .unwrap(),
    ];
    let extraction = |images: Vec<Vec<u8>>| Extraction {
        parent: crate::artifacts::evidence::Snapshot::new(b"parent"),
        method: "fixture".into(),
        coverage: Coverage::RenderedPages,
        images: (1..)
            .zip(images)
            .map(|(page, png)| Candidate {
                png,
                location: Location::PdfPage { page },
            })
            .collect(),
        errors: Vec::new(),
    };
    let ocr = |fails: Vec<u8>| OneWordOcr { fails };

    // The pixel rule fails on page 2; OCR succeeds on both pages.
    let backend = ocr(Vec::new());
    let report = super::lint_extracted_images(
        extraction(vec![png(2), png(3)]),
        &rules,
        Some(super::ImageOcr {
            backend: &backend,
            language: "eng",
            derivation: "image-ocr",
        }),
        None,
        None,
    )
    .await;
    let artifact = &report.artifacts()[0];
    let failed = failed_rules(artifact);
    assert_eq!(failed, ["test/fussy-pixels"], "{:?}", artifact.failures());
    assert!(
        artifact.failures()[0].message.starts_with("page 2: "),
        "{:?}",
        artifact.failures()
    );
    assert_eq!(artifact.findings().len(), 2);
    for finding in artifact.findings() {
        assert_eq!(finding.derivations, ["image-ocr"]);
        assert!(finding.origin.is_some());
    }
    assert!(
        artifact
            .completed()
            .iter()
            .any(|id| id.as_str() == "test/custom-prose"),
        "{:?}",
        artifact.completed()
    );

    // OCR fails on page 2; the pixel rule passes both pages.
    let backend = ocr(png(5));
    let report = super::lint_extracted_images(
        extraction(vec![png(2), png(5)]),
        &rules,
        Some(super::ImageOcr {
            backend: &backend,
            language: "eng",
            derivation: "image-ocr",
        }),
        None,
        None,
    )
    .await;
    let artifact = &report.artifacts()[0];
    let failed = failed_rules(artifact);
    assert_eq!(failed, ["test/custom-prose"], "{:?}", artifact.failures());
    assert_eq!(
        artifact.findings().len(),
        1,
        "page 1's OCR finding survives"
    );
    assert!(
        artifact
            .completed()
            .iter()
            .any(|id| id.as_str() == "test/fussy-pixels"),
        "{:?}",
        artifact.completed()
    );
}

/// Reports the services it receives, and declares those its options name.
struct Curious;

#[derive(Clone, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct Declares {
    declares: Vec<RuleService>,
}

fn received(services: super::Services<'_>) -> Vec<RuleService> {
    let web = services.provider.and_then(OpenRouter::verifier);
    [
        (RuleService::DecisionModel, services.provider.is_some()),
        (RuleService::WebSearch, web.is_some()),
        (RuleService::UrlRetrieval, services.urls.is_some()),
        (RuleService::IssueStates, services.issues.is_some()),
        (RuleService::ProjectFiles, services.project.is_some()),
    ]
    .into_iter()
    .filter_map(|(service, present)| present.then_some(service))
    .collect()
}

impl RuleDefinition for Curious {
    type Options = Declares;
    type Prepared = PreparedAsyncMarkdown;
    fn metadata() -> Metadata {
        metadata("test/curious", Analysis::MarkdownStructure)
    }
    fn metadata_for(options: &Declares) -> Metadata {
        Metadata {
            services: RuleServices::of(&options.declares),
            ..Self::metadata()
        }
    }
    fn validate(_: &mut Declares) -> Result<(), String> {
        Ok(())
    }
    fn prepare(_: Declares) -> Result<PreparedAsyncMarkdown, String> {
        Ok(PreparedAsyncMarkdown(Arc::new(|_, services, _, _| {
            Box::pin(async move {
                CheckResult {
                    errors: vec![format!("received {:?}", received(services)).into()],
                    ..CheckResult::default()
                }
            })
        })))
    }
}

struct Unused;
impl crate::url_fetch::UrlFetcher for Unused {
    fn fetch<'a>(
        &'a self,
        _: &'a str,
        _: &'a crate::cancellation::Cancellation,
    ) -> std::pin::Pin<Box<dyn Future<Output = crate::url_fetch::FetchOutcome> + Send + 'a>> {
        unreachable!("the rule only looks at its services")
    }
}
impl crate::issue_state::IssueTransport for Unused {
    fn get<'a>(
        &'a self,
        _: &'a str,
        _: Option<&'a str>,
    ) -> crate::issue_state::IssueTransportFuture<'a> {
        unreachable!("the rule only looks at its services")
    }
}

#[tokio::test]
async fn a_rule_receives_only_the_services_it_declares() {
    use RuleService::{DecisionModel, IssueStates, ProjectFiles, UrlRetrieval, WebSearch};
    let client = || OpenRouter::new("key", crate::decisions::OpenRouterConfig::default()).unwrap();
    let provider = client().with_verifier(client());
    let urls = crate::url_fetch::UrlRetrieval::new(
        Arc::new(Unused),
        crate::url_fetch::CacheStorage::Disabled,
    );
    let issues = crate::issue_state::IssueStates::new(
        Arc::new(Unused),
        crate::issue_state::IssueCacheStorage::Disabled,
    );
    let offered = super::Services {
        provider: Some(&provider),
        urls: Some(&urls),
        issues: Some(&issues),
        project: Some(Err("no inventory")),
    };
    let registry = Registry::new([Descriptor::of::<Curious>()]).unwrap();
    for declares in [
        vec![],
        vec![DecisionModel],
        vec![DecisionModel, WebSearch],
        vec![UrlRetrieval],
        vec![IssueStates],
        vec![ProjectFiles],
    ] {
        let rule = registry
            .configure("test/curious", serde_json::json!({"declares": declares}))
            .unwrap();
        assert_eq!(received(super::Granted::new(offered).to(&rule)), declares);

        let report = super::lint_document(
            &Document::parse("Evidence"),
            &[rule],
            offered,
            &crate::cancellation::Cancellation::default(),
        )
        .await;
        // This stage reads only the checked file, whatever the rule declares.
        let visible: Vec<_> = declares
            .into_iter()
            .filter(|s| *s != ProjectFiles)
            .collect();
        let errors = report.artifacts()[0].execution_errors();
        assert_eq!(errors[0].to_string(), format!("received {visible:?}"));
    }

    let Err(error) = registry.configure(
        "test/curious",
        serde_json::json!({"declares": ["web-search"]}),
    ) else {
        panic!("web search without a model must be rejected");
    };
    assert!(
        error.contains("web search also requires a decision model"),
        "{error}"
    );
}

#[test]
fn a_planning_run_withholds_the_network() {
    use RuleService::{DecisionModel, IssueStates, ProjectFiles, UrlRetrieval};
    let assumptions = crate::accounting::Assumptions::parse(
        r#"{"source":"offline fixture","budget_usd":1,"models":{"typesafe/jev-1.14":{"per_request":0.01,"input_per_million":0,"output_per_million":0,"bytes_per_token":4,"output_tokens":0}}}"#,
    )
    .unwrap();
    let planner = OpenRouter::new("key", crate::decisions::OpenRouterConfig::default())
        .unwrap()
        .with_account(crate::accounting::Account::new(assumptions, true).unwrap())
        .unwrap();
    let urls = crate::url_fetch::UrlRetrieval::new(
        Arc::new(Unused),
        crate::url_fetch::CacheStorage::Disabled,
    );
    let issues = crate::issue_state::IssueStates::new(
        Arc::new(Unused),
        crate::issue_state::IssueCacheStorage::Disabled,
    );
    let granted = super::Granted::new(super::Services {
        provider: Some(&planner),
        urls: Some(&urls),
        issues: Some(&issues),
        project: Some(Err("no inventory")),
    });
    let registry = Registry::new([Descriptor::of::<Curious>()]).unwrap();
    for (declares, receives, unplanned) in [
        (vec![UrlRetrieval], vec![], true),
        (vec![IssueStates], vec![], true),
        (
            vec![DecisionModel, UrlRetrieval],
            vec![DecisionModel],
            false,
        ),
        (vec![ProjectFiles], vec![ProjectFiles], false),
    ] {
        let rule = registry
            .configure("test/curious", serde_json::json!({"declares": declares}))
            .unwrap();
        assert_eq!(received(granted.to(&rule)), receives);
        assert_eq!(granted.unplanned(&rule), unplanned, "{declares:?}");
    }
}

#[test]
fn a_synchronous_runner_names_the_service_that_a_rule_needs() {
    let rule = Registry::new([Descriptor::of::<Curious>()])
        .unwrap()
        .configure(
            "test/curious",
            serde_json::json!({"declares": ["url-retrieval"]}),
        )
        .unwrap();
    let needs = rule.metadata().services().to_string();
    let error = super::applicability::Runner::synchronous(crate::formats::InputKind::Markdown)
        .validate(&[rule], false)
        .unwrap_err()
        .to_string();
    assert!(
        error.starts_with(&format!("test/curious needs {needs},")),
        "{error}"
    );
}

#[test]
fn linked_stage_extracts_declarations_only_when_a_rule_needs_them() {
    use super::{
        linked_source::{Linked, LinkedFiles, LinkedInputs, lint_linked_source},
        rule_executor::PreparedSourceFile,
    };
    use crate::{formats::Format, rule_definition::SourceRequirements};

    struct NoLinks;
    impl LinkedFiles for NoLinks {
        fn read(&self, _: &str) -> Linked {
            Linked::Missing
        }
    }

    static OBSERVED: std::sync::Mutex<Vec<bool>> = std::sync::Mutex::new(Vec::new());
    struct Probe<const COMMENTS_ONLY: bool>;
    impl<const COMMENTS_ONLY: bool> RuleDefinition for Probe<COMMENTS_ONLY> {
        type Options = Options;
        type Prepared = PreparedSourceFile;

        fn metadata() -> Metadata {
            let id = if COMMENTS_ONLY {
                "test/comments"
            } else {
                "test/declarations"
            };
            metadata(id, Analysis::LinkedSource)
        }
        fn validate(_: &mut Options) -> Result<(), String> {
            Ok(())
        }
        fn prepare(_: Options) -> Result<PreparedSourceFile, String> {
            Ok(PreparedSourceFile(Arc::new(|file, _| {
                OBSERVED
                    .lock()
                    .unwrap()
                    .push(file.facts.declarations.is_some());
                CheckResult::default()
            })))
        }
    }

    let mut comments = Descriptor::of::<Probe<true>>();
    comments.source_requirements = SourceRequirements::Comments;
    let registry = Registry::new([comments, Descriptor::of::<Probe<false>>()]).unwrap();
    let rules = ["test/comments", "test/declarations"]
        .map(|id| registry.configure(id, serde_json::json!({})).unwrap());
    let inputs = LinkedInputs {
        path: "a.rs",
        files: &NoLinks,
    };
    let source = "// note\nconst X: u8 = 1;";
    for (selected, expected) in [(&rules[..1], &[false][..]), (&rules[..], &[true, true][..])] {
        let (report, others) = lint_linked_source(
            Format::from_path(inputs.path).unwrap(),
            source,
            selected,
            inputs,
        );
        assert!(others.is_empty());
        assert_eq!(
            report.unwrap().completion(),
            super::run_results::Completion::Complete
        );
        assert_eq!(std::mem::take(&mut *OBSERVED.lock().unwrap()), expected);
    }
}
