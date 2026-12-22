//! Immutable registry, typed factory, and invocation-isolation contracts.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test assertions")]
mod common;
use omnicaliber_core::{
    Severity,
    artifacts::markdown::Document,
    artifacts::{
        prose::{Occurrence, ProseView},
        text::ProseArtifact,
    },
    execution::{Finding, rule_executor::PreparedProse},
    finding_management::suppressions::Suppressions,
    rule_definition::{Descriptor, Metadata, ProseCheck, Registry, RuleDefinition},
    rule_id::RuleId,
    rules::{
        CheckResult, Locality,
        catalog::{Analysis, RuleDoc},
    },
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

#[derive(Clone, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct Options {
    #[serde(default = "minimum")]
    minimum: usize,
}
fn minimum() -> usize {
    2
}

fn metadata(id: &'static str) -> Metadata {
    Metadata {
        id: RuleId::from_static(id),
        docs: RuleDoc {
            summary: "Reports test markers.",
            rationale: "Tests registry dispatch.",
            fix: "Remove the marker.",
            limitations: &[],
        },
        analysis: Analysis::Prose,
        services: omnicaliber_core::rule_services::RuleServices::NONE,
        fix_safety: None,
        severity: Severity::Warning,
        locality: Locality::Document,
        confidence_threshold: None,
        supports_confidence_threshold: false,
        available_in_browser: true,
        supports_comment_bodies: true,
        on_by_default: false,
        semantics: "fixture-v1".into(),
    }
}
struct Probe;
struct Prepared {
    minimum: usize,
}
impl RuleDefinition for Probe {
    type Options = Options;
    type Prepared = PreparedProse;
    fn metadata() -> Metadata {
        metadata("example/probe")
    }
    fn validate(options: &mut Options) -> Result<(), String> {
        if options.minimum == 0 {
            Err("minimum must be positive".into())
        } else {
            Ok(())
        }
    }
    fn prepare(options: Options) -> Result<Self::Prepared, String> {
        Ok(PreparedProse(Arc::new(Prepared {
            minimum: options.minimum,
        })))
    }
}
impl ProseCheck for Prepared {
    fn evaluate(
        &self,
        _document: &dyn ProseArtifact,
        prose: &ProseView,
        _occurrences: &[Occurrence],
        _suppressions: &Suppressions,
    ) -> CheckResult {
        let mut result = CheckResult::default();
        if prose.text().len() >= self.minimum {
            let occurrence = prose.occurrence(0..1).unwrap();
            result.findings.push(Finding {
                rule_id: RuleId::from_static("example/probe"),
                finding_code: None,
                reference_type: None,
                structured: None,
                message: "marker".into(),
                span: occurrence.spans[0].clone(),
                related: Vec::new(),
                frequency: None,
                confidence: None,
                fix: None,
            });
        }
        if prose.text().contains("failure") {
            result.errors.push("independent target failed".into());
        }
        result
    }
}

#[test]
fn independent_assemblies_reject_duplicate_ids_without_global_installation() {
    let first = Registry::new([Descriptor::of::<Probe>()]).unwrap();
    let second = Registry::new([Descriptor::of::<NativeOnly>()]).unwrap();
    assert_eq!(first.definitions().count(), 1);
    assert_eq!(second.definitions().count(), 1);
    assert!(Registry::new([Descriptor::of::<Probe>(), Descriptor::of::<Probe>()]).is_err());
    assert!(first.configure("example/probe", json!({})).is_ok());
    assert!(
        Registry::default()
            .configure("example/probe", json!({}))
            .is_err()
    );
}

#[test]
fn defaults_custom_settings_and_semantic_validation_share_one_contract() {
    let registry = Registry::new([Descriptor::of::<Probe>()]).unwrap();
    assert_eq!(
        registry
            .configure("example/probe", json!({}))
            .unwrap()
            .options(),
        &json!({"minimum": 2})
    );
    assert_eq!(
        registry
            .configure("example/probe", json!({"minimum": 4}))
            .unwrap()
            .options(),
        &json!({"minimum": 4})
    );
    assert!(
        registry
            .configure("example/probe", json!({"minimum": 0}))
            .is_err()
    );
    assert!(
        registry
            .configure("example/probe", json!({"unexpected": true}))
            .is_err()
    );
    let schema = registry.get("example/probe").unwrap().options_schema();
    assert!(jsonschema::is_valid(schema, &json!({"minimum": 4})));
    assert!(!jsonschema::is_valid(schema, &json!({"minimum": "four"})));
}

struct NativeOnly;
impl RuleDefinition for NativeOnly {
    type Options = Options;
    type Prepared = PreparedProse;
    fn metadata() -> Metadata {
        let mut result = metadata("example/native");
        result.available_in_browser = false;
        result
    }
    fn validate(options: &mut Options) -> Result<(), String> {
        Probe::validate(options)
    }
    fn prepare(options: Options) -> Result<Self::Prepared, String> {
        Probe::prepare(options)
    }
}
#[test]
fn unavailable_rules_remain_describable_and_disabled_options_are_validated() {
    let registry = Registry::new([Descriptor::of::<NativeOnly>()])
        .unwrap()
        .for_browser();
    assert_eq!(registry.definitions().count(), 1);
    assert!(registry.validate("example/native", json!({})).is_ok());
    assert!(
        registry
            .configure("example/native", json!({}))
            .unwrap_err()
            .contains("browser")
    );
    let valid: omnicaliber_core::config::Config =
        serde_json::from_value(json!({"rules":{"example/native":{"enabled":false}}})).unwrap();
    assert!(valid.select(&registry, &[]).unwrap().is_empty());
    let invalid: omnicaliber_core::config::Config = serde_json::from_value(
        json!({"rules":{"example/native":{"enabled":false,"options":{"minimum":0}}}}),
    )
    .unwrap();
    assert!(
        invalid
            .select(&registry, &[])
            .unwrap_err()
            .contains("minimum")
    );
}

struct WrongStage;
impl RuleDefinition for WrongStage {
    type Options = Options;
    type Prepared = PreparedProse;
    fn metadata() -> Metadata {
        let mut result = metadata("example/wrong-stage");
        result.analysis = Analysis::ImagePixels;
        result
    }
    fn validate(options: &mut Options) -> Result<(), String> {
        Probe::validate(options)
    }
    fn prepare(options: Options) -> Result<Self::Prepared, String> {
        Probe::prepare(options)
    }
}
#[test]
fn evaluator_must_supply_the_declared_analysis_before_execution() {
    assert!(
        Registry::new([Descriptor::of::<WrongStage>()])
            .unwrap_err()
            .contains("declared analysis")
    );
}

static VALIDATIONS: AtomicUsize = AtomicUsize::new(0);
static PREPARATIONS: AtomicUsize = AtomicUsize::new(0);
struct Counted;
impl RuleDefinition for Counted {
    type Options = Options;
    type Prepared = PreparedProse;
    fn metadata() -> Metadata {
        metadata("example/counted")
    }
    fn validate(options: &mut Options) -> Result<(), String> {
        VALIDATIONS.fetch_add(1, Ordering::SeqCst);
        Probe::validate(options)
    }
    fn prepare(options: Options) -> Result<Self::Prepared, String> {
        PREPARATIONS.fetch_add(1, Ordering::SeqCst);
        Probe::prepare(options)
    }
}
#[test]
fn concurrent_identical_configuration_validates_and_prepares_once() {
    let registry = Registry::new([Descriptor::of::<Counted>()]).unwrap();
    assert_eq!(registry.catalog()[0]["id"], "example/counted");
    assert_eq!(VALIDATIONS.load(Ordering::SeqCst), 0);
    assert_eq!(PREPARATIONS.load(Ordering::SeqCst), 0);
    let workers: Vec<_> = (0..8)
        .map(|_| {
            let registry = registry.clone();
            std::thread::spawn(move || registry.configure("example/counted", json!({})).unwrap())
        })
        .collect();
    for worker in workers {
        worker.join().unwrap();
    }
    registry
        .configure("example/counted", json!({"minimum": 2}))
        .unwrap();
    assert_eq!(VALIDATIONS.load(Ordering::SeqCst), 1);
    assert_eq!(PREPARATIONS.load(Ordering::SeqCst), 1);
}

#[test]
fn new_prose_definition_runs_without_core_identity_switches_and_has_isolated_state() {
    let registry = Registry::new([Descriptor::of::<Probe>()]).unwrap();
    let rule = registry.configure("example/probe", json!({})).unwrap();
    let workers: Vec<_> = ["long text", "x", "other text", "x"]
        .into_iter()
        .map(|source| {
            let rule = rule.clone();
            std::thread::spawn(move || {
                common::lint(&Document::parse(source), &[rule])
                    .unwrap()
                    .len()
            })
        })
        .collect();
    let counts: Vec<_> = workers
        .into_iter()
        .map(|worker| worker.join().unwrap())
        .collect();
    assert_eq!(counts, [1, 0, 1, 0]);
}

#[tokio::test]
async fn findings_survive_independent_evaluator_failures() {
    let registry = Registry::new([Descriptor::of::<Probe>()]).unwrap();
    let rule = registry.configure("example/probe", json!({})).unwrap();
    let document = Document::parse("failure marker");
    let report = omnicaliber_core::semantic::lint_prose_async(&document, &[rule], None).await;
    assert_eq!(report.artifacts()[0].findings().len(), 1);
    assert!(!report.artifacts()[0].failures().is_empty());
}

#[test]
fn shipped_suites_have_unique_complete_metadata_and_direct_terminology_options() {
    let registry = Registry::new(
        omnicaliber_core::rules::suite()
            .into_iter()
            .chain(rules_standard::suite())
            .chain(rules_engineering::suite())
            .chain(rules_contrib::suite())
            .chain(rules_unslop::suite()),
    )
    .unwrap();
    assert_eq!(
        registry.definitions().count(),
        omnicaliber_core::rules::suite().len()
            + rules_standard::suite().len()
            + rules_engineering::suite().len()
            + rules_contrib::suite().len()
            + rules_unslop::suite().len()
    );
    for (id, suite) in [
        ("suppression-reason", "core"),
        ("preferred-terms", "standard"),
        ("no-em-dash", "unslop"),
        ("todo-date", "engineering"),
        ("documentation", "contrib"),
    ] {
        let canonical = format!("omnicaliber/{id}");
        let rule = registry.get(&canonical).unwrap();
        assert_eq!(rule.provenance().suite, suite);
        assert_eq!(rule.provenance().maturity(), "stable");
        assert_eq!(rule.metadata().on_by_default, suite == "core");
    }
    assert!(registry.get("omnicaliber/required-sections").is_some());
    for descriptor in registry.definitions() {
        assert!(descriptor.metadata().id().starts_with("omnicaliber/"));
        assert_ne!(descriptor.metadata().docs().summary, "");
    }
    let rule = registry
        .configure(
            "omnicaliber/preferred-terms",
            json!({"terms":{"utilize":"use"}}),
        )
        .unwrap();
    assert_eq!(rule.options()["terms"], json!({"utilize":"use"}));
    assert_eq!(rule.options()["whole_words"], true);
    assert!(rule.options().get("preferred_terms").is_none());
    assert_eq!(
        rule.metadata().fix_safety,
        Some(omnicaliber_core::execution::fix::FixSafety::Unsafe)
    );
    assert!(
        registry
            .configure(
                "omnicaliber/preferred-terms",
                json!({"preferred_terms":{"terms":{"utilize":"use"}}})
            )
            .is_err()
    );
    let description = omnicaliber_core::describe::RuleDescription::new(
        &rule,
        &omnicaliber_core::finding_management::FindingPolicy::default(),
    );
    assert_eq!(description.options, rule.options().clone());
}

#[test]
fn options_overrides_replace_whole_objects_and_null_inherits() {
    let registry = Registry::new([Descriptor::of::<Probe>()]).unwrap();
    let config: omnicaliber_core::config::Config = serde_json::from_value(json!({
        "rules": {"example/probe": {"options": {"minimum": 5}}},
        "overrides": [
            {"files": ["reset.md"], "rules": {"example/probe": {"options": {}}}},
            {"files": ["inherit.md"], "rules": {"example/probe": {"options": null}}}
        ]
    }))
    .unwrap();
    let scoped = config
        .compile(&registry, std::path::Path::new("/project"))
        .unwrap();
    assert_eq!(
        scoped
            .select(Some(std::path::Path::new("/project/reset.md")), &[])
            .unwrap()
            .builtin[0]
            .options()["minimum"],
        2
    );
    assert_eq!(
        scoped
            .select(Some(std::path::Path::new("/project/inherit.md")), &[])
            .unwrap()
            .builtin[0]
            .options()["minimum"],
        5
    );
    let invalid: omnicaliber_core::config::Config = serde_json::from_value(json!({
        "rules": {"example/probe": {}},
        "overrides": [{"files": ["unmatched.md"], "rules": {"example/probe": {"enabled": false,"options": {"minimum": 0}}}}]
    })).unwrap();
    assert!(
        invalid
            .compile(&registry, std::path::Path::new("/project"))
            .is_err()
    );
}

static OCCURRENCES: omnicaliber_core::registry::OccurrencePolicy =
    omnicaliber_core::registry::OccurrencePolicy::new(
        "example/exclamations",
        "!",
        |_, _| true,
        |_, occurrence| occurrence.spans[0].clone(),
    );
static CONFLICTING_OCCURRENCES: omnicaliber_core::registry::OccurrencePolicy =
    omnicaliber_core::registry::OccurrencePolicy::new(
        "example/exclamations",
        "?",
        |_, _| true,
        |_, occurrence| occurrence.spans[0].clone(),
    );
struct OccurrenceDefinition;
struct OccurrenceCheck;
impl RuleDefinition for OccurrenceDefinition {
    type Options = Options;
    type Prepared = PreparedProse;
    fn metadata() -> Metadata {
        metadata("example/occurrences")
    }
    fn occurrence_policy() -> Option<&'static omnicaliber_core::registry::OccurrencePolicy> {
        Some(&OCCURRENCES)
    }
    fn validate(options: &mut Options) -> Result<(), String> {
        Probe::validate(options)
    }
    fn prepare(_options: Options) -> Result<Self::Prepared, String> {
        Ok(PreparedProse(Arc::new(OccurrenceCheck)))
    }
}
impl ProseCheck for OccurrenceCheck {
    fn occurrence_policy(&self) -> Option<&'static omnicaliber_core::registry::OccurrencePolicy> {
        Some(&OCCURRENCES)
    }
    fn evaluate(
        &self,
        _document: &dyn ProseArtifact,
        _prose: &ProseView,
        occurrences: &[Occurrence],
        _suppressions: &Suppressions,
    ) -> CheckResult {
        CheckResult {
            findings: occurrences
                .iter()
                .map(|occurrence| Finding {
                    rule_id: RuleId::from_static("example/occurrences"),
                    finding_code: None,
                    reference_type: None,
                    structured: None,
                    message: "exclamation".into(),
                    span: occurrence.spans[0].clone(),
                    related: Vec::new(),
                    frequency: None,
                    confidence: None,
                    fix: None,
                })
                .collect(),
            ..Default::default()
        }
    }
}
struct ConflictingOccurrenceDefinition;
impl RuleDefinition for ConflictingOccurrenceDefinition {
    type Options = Options;
    type Prepared = PreparedProse;
    fn metadata() -> Metadata {
        metadata("example/conflicting-occurrences")
    }
    fn occurrence_policy() -> Option<&'static omnicaliber_core::registry::OccurrencePolicy> {
        Some(&CONFLICTING_OCCURRENCES)
    }
    fn validate(options: &mut Options) -> Result<(), String> {
        Probe::validate(options)
    }
    fn prepare(_options: Options) -> Result<Self::Prepared, String> {
        panic!("conflicting registry must not prepare evaluators")
    }
}
#[test]
fn package_owned_occurrences_work_and_incompatible_registrations_fail_atomically() {
    let registry = Registry::new([Descriptor::of::<OccurrenceDefinition>()]).unwrap();
    let rule = registry
        .configure("example/occurrences", json!({}))
        .unwrap();
    assert_eq!(
        common::lint(&Document::parse("One! Two!"), &[rule])
            .unwrap()
            .len(),
        2
    );
    assert!(
        Registry::new([
            Descriptor::of::<OccurrenceDefinition>(),
            Descriptor::of::<ConflictingOccurrenceDefinition>()
        ])
        .unwrap_err()
        .contains("conflicting occurrence policy")
    );
}

#[test]
fn typed_terminology_and_json_use_identical_normalized_settings() {
    let policy = rules_standard::PreferredTermsOptions {
        terms: std::collections::BTreeMap::from([("utilize".into(), "use".into())]),
        scope: omnicaliber_core::artifacts::scopes::ProseScope::default(),
        case_sensitive: false,
        whole_words: true,
        allow: Vec::new(),
    };
    let typed = policy.into_rule().unwrap();
    let registry = Registry::new(rules_standard::suite()).unwrap();
    let serialized = registry
        .configure(
            "omnicaliber/preferred-terms",
            json!({"terms":{"utilize":"use"}}),
        )
        .unwrap();
    assert_eq!(typed.options(), serialized.options());
    let invalid = registry
        .configure(
            "omnicaliber/preferred-terms",
            json!({"terms":{"utilize":17}}),
        )
        .unwrap_err();
    assert!(invalid.contains("omnicaliber/preferred-terms"));
    assert!(invalid.contains("options/terms/utilize"));
}

#[test]
fn common_requirement_overrides_inherit_null_from_the_previous_effective_entry() {
    let registry = Registry::new([Descriptor::of::<Probe>()]).unwrap();
    let config: omnicaliber_core::config::Config = serde_json::from_value(json!({
        "rules": {"example/probe": {"requires":"genre/email@1"}},
        "facets": {"genre": {"question":"Choose the declared genre"}},
        "overrides": [
            {"files":["*.md"],"rules":{"example/probe":{"requires":"genre/spec@1"}}},
            {"files":["guide.md"],"rules":{"example/probe":{"requires":null}}}
        ]
    }))
    .unwrap();
    let scoped = config
        .compile(&registry, std::path::Path::new("/project"))
        .unwrap();
    assert_eq!(
        scoped.facet_plan(None).unwrap().requires()["example/probe"].to_string(),
        "genre/email@1"
    );
    assert_eq!(
        scoped
            .facet_plan(Some(std::path::Path::new("/project/guide.md")))
            .unwrap()
            .requires()["example/probe"]
            .to_string(),
        "genre/spec@1"
    );
}

/// A probe that reads linked files but claims only the checked file matters.
struct Narrow;
impl RuleDefinition for Narrow {
    type Options = Options;
    type Prepared = omnicaliber_core::execution::rule_executor::PreparedLinkedSource;
    fn metadata() -> Metadata {
        let mut result = metadata("example/narrow");
        result.analysis = Analysis::LinkedSource;
        result
    }
    fn validate(_: &mut Options) -> Result<(), String> {
        Ok(())
    }
    fn prepare(_: Options) -> Result<Self::Prepared, String> {
        Ok(
            omnicaliber_core::execution::rule_executor::PreparedLinkedSource(Arc::new(
                |_, _, _| CheckResult::default(),
            )),
        )
    }
}

/// A probe that declares `Project` until its options narrow it.
struct Narrowing;
impl RuleDefinition for Narrowing {
    type Options = Options;
    type Prepared = omnicaliber_core::execution::rule_executor::PreparedLinkedSource;
    fn metadata() -> Metadata {
        let mut result = metadata("example/narrowing");
        result.analysis = Analysis::LinkedSource;
        result.locality = Locality::Project;
        result
    }
    fn metadata_for(options: &Options) -> Metadata {
        let mut result = Self::metadata();
        if options.minimum == 0 {
            result.locality = Locality::Document;
        }
        result
    }
    fn validate(_: &mut Options) -> Result<(), String> {
        Ok(())
    }
    fn prepare(options: Options) -> Result<Self::Prepared, String> {
        Narrow::prepare(options)
    }
}

#[test]
fn a_rule_that_reads_other_files_must_declare_project_locality() {
    let error = Registry::new([Descriptor::of::<Narrow>()]).unwrap_err();
    assert!(
        error.contains("example/narrow") && error.contains("`project`"),
        "{error}"
    );

    let registry = Registry::new([Descriptor::of::<Narrowing>()]).unwrap();
    assert!(registry.configure("example/narrowing", json!({})).is_ok());
    let error = registry
        .configure("example/narrowing", json!({"minimum": 0}))
        .unwrap_err();
    assert!(error.contains("`project`"), "{error}");
}

/// A stage that denies reading other files but builds an executor that does.
struct Mislabeled(omnicaliber_core::execution::rule_executor::PreparedLinkedSource);
impl omnicaliber_core::execution::rule_executor::PreparedExecutor for Mislabeled {
    fn supports(analysis: Analysis) -> bool {
        analysis == Analysis::LinkedSource
    }
    fn asynchronous() -> bool {
        false
    }
    fn reads_other_files() -> bool {
        false
    }
    fn into_executor(self) -> omnicaliber_core::execution::rule_executor::Executor {
        self.0.into_executor()
    }
}
struct MislabeledStage;
impl RuleDefinition for MislabeledStage {
    type Options = Options;
    type Prepared = Mislabeled;
    fn metadata() -> Metadata {
        Narrow::metadata()
    }
    fn validate(_: &mut Options) -> Result<(), String> {
        Ok(())
    }
    fn prepare(options: Options) -> Result<Self::Prepared, String> {
        Narrow::prepare(options).map(Mislabeled)
    }
}

#[test]
fn configuring_checks_the_prepared_executor_against_the_declared_locality() {
    let registry = Registry::new([Descriptor::of::<MislabeledStage>()]).unwrap();
    let error = registry.configure("example/narrow", json!({})).unwrap_err();
    assert!(error.contains("`project`"), "{error}");
}

/// [`Probe`] as a default rule, with `CASE` choosing what makes it unfit to be one.
struct DefaultProbe<const CASE: u8>;
impl<const CASE: u8> RuleDefinition for DefaultProbe<CASE> {
    const STABLE: bool = CASE != 3;
    type Options = Options;
    type Prepared = PreparedProse;
    fn metadata() -> Metadata {
        let mut metadata = metadata("example/default");
        metadata.on_by_default = true;
        metadata.available_in_browser = CASE != 1;
        metadata
    }
    fn validate(_: &mut Options) -> Result<(), String> {
        if CASE == 2 {
            return Err("minimum is required".into());
        }
        Ok(())
    }
    fn prepare(options: Options) -> Result<Self::Prepared, String> {
        Probe::prepare(options)
    }
}

#[test]
fn a_default_rule_must_run_in_every_host_without_settings() {
    assert!(Registry::new([Descriptor::of::<DefaultProbe<0>>()]).is_ok());
    for (descriptor, expected) in [
        (Descriptor::of::<DefaultProbe<3>>(), "preview"),
        (
            Descriptor::of::<DefaultProbe<0>>().in_suite("contrib"),
            "contrib",
        ),
        (Descriptor::of::<DefaultProbe<1>>(), "run in every host"),
        (Descriptor::of::<DefaultProbe<2>>(), "minimum is required"),
    ] {
        let error = Registry::new([descriptor]).unwrap_err();
        assert!(error.contains(expected), "{error}");
    }
}
