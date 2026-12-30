//! Typed rule contracts and immutable per-host registries.
use crate::{
    artifacts::{
        prose::{Occurrence, ProseView},
        text::ProseArtifact,
    },
    execution::{
        reference_view::Binding,
        rule_executor::{Executor, PreparedExecutor},
    },
    finding_management::suppressions::Suppressions,
    registry::OccurrencePolicy,
    rule_id::{KnownRules, RuleId},
    rule_services::{RuleService, RuleServices},
    rules::{
        CheckResult, Locality,
        catalog::{Analysis, RuleDoc},
    },
    severity::Severity,
};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, OnceLock},
};

/// Declaration marker consumed by the host-side registration generator.
#[macro_export]
macro_rules! rule_definition {
    ($definition:ty) => {};
}

/// Authoritative policy metadata, independent of package and suite membership.
#[derive(Clone, Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is an independent property that a rule declares"
)]
pub struct Metadata {
    /// Canonical public identity.
    pub id: RuleId,
    /// Trigger, rationale, remedy, and limitations.
    pub docs: RuleDoc,
    /// Required input analysis.
    pub analysis: Analysis,
    /// Every host service the rule uses. The rule receives no other service, so
    /// one that it forgets to declare is absent when it runs.
    pub services: RuleServices,
    /// Declared automatic-fix safety, absent when the rule emits no fixes.
    pub fix_safety: Option<crate::execution::fix::FixSafety>,
    /// Default reporting severity.
    pub severity: Severity,
    /// Which file contents can change a judgment. It must be
    /// [`Locality::Project`] when the execution stage reads other files.
    pub locality: Locality,
    /// Default confidence filter, if meaningful for this rule.
    pub confidence_threshold: Option<f64>,
    /// Whether callers can override a confidence filter.
    pub supports_confidence_threshold: bool,
    /// Whether the browser host supports this definition's analysis and services.
    pub available_in_browser: bool,
    /// Whether execution supports extracted code-comment bodies.
    pub supports_comment_bodies: bool,
    /// Whether the rule runs unless a configuration turns it off. Such a rule must
    /// accept empty options and run in every host, so it can't need a service.
    pub on_by_default: bool,
    /// Rule-owned evaluation compatibility contribution.
    pub semantics: String,
}
/// Escape rule documentation, which is plain text, so that Markdown syntax in it
/// (such as a `*|merge|*` token) renders literally.
#[must_use]
pub fn markdown_text(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        if matches!(character, '\\' | '`' | '*' | '[' | ']' | '<') {
            escaped.push('\\');
        }
        escaped.push(character);
    }
    escaped
}

/// The public page that `export-rules` generates, with one heading for each rule.
const REFERENCE_PAGE: &str = "https://www.omnicaliber.com/reference/rules/";

impl Metadata {
    /// Canonical identity.
    #[must_use]
    pub fn id(&self) -> &str {
        self.id.as_str()
    }
    /// Input analysis required by the rule.
    #[must_use]
    pub const fn analysis(&self) -> Analysis {
        self.analysis
    }
    /// Every host service the rule uses.
    #[must_use]
    pub const fn services(&self) -> RuleServices {
        self.services
    }
    /// Whether the rule uses `service`.
    #[must_use]
    pub const fn needs(&self, service: RuleService) -> bool {
        self.services.contains(service)
    }
    /// Which file contents can change a judgment.
    #[must_use]
    pub const fn locality(&self) -> Locality {
        self.locality
    }
    /// Default severity before effective policy overrides.
    #[must_use]
    pub const fn default_severity(&self) -> Severity {
        self.severity
    }
    /// Authoritative documentation.
    #[must_use]
    pub const fn docs(&self) -> RuleDoc {
        self.docs
    }
    /// This rule's section of the published rule reference. `None` unless it's a
    /// first-party rule, because the page lists no others.
    #[must_use]
    pub fn documentation_url(&self) -> Option<String> {
        // The site derives an anchor from the heading, which is the ID. It drops the `/`.
        self.id()
            .strip_prefix("omnicaliber/")
            .map(|name| format!("{REFERENCE_PAGE}#omnicaliber{name}"))
    }
    /// Default confidence filter.
    #[must_use]
    pub const fn default_confidence_threshold(&self) -> Option<f64> {
        self.confidence_threshold
    }
    /// Whether confidence filtering is supported.
    #[must_use]
    pub const fn supports_confidence_threshold(&self) -> bool {
        self.supports_confidence_threshold
    }
    /// Whether browser selection can execute this definition.
    #[must_use]
    pub const fn available_in_browser(&self) -> bool {
        self.available_in_browser
    }
}

/// A prepared prose evaluator contains no invocation-specific mutable state.
pub trait ProseCheck: Send + Sync {
    /// Shared occurrence preparation, absent when this evaluator does not consume it.
    fn occurrence_policy(&self) -> Option<&'static OccurrencePolicy> {
        None
    }
    /// Evaluate one artifact with shared analysis and suppression bookkeeping.
    fn evaluate(
        &self,
        document: &dyn ProseArtifact,
        prose: &ProseView,
        occurrences: &[Occurrence],
        suppressions: &Suppressions,
    ) -> CheckResult;
}

/// Engine-owned suppression finalization rather than a no-op prose callback.
#[derive(Clone)]
pub struct PreparedSuppressionFinalizer;

/// An engine-owned check over the suppression directives in a file. No directive
/// hides its findings, because one could then excuse itself.
#[derive(Clone, Copy)]
pub struct PreparedSuppressionCheck(pub fn(&Suppressions) -> CheckResult);

/// Facts a linked-source rule needs from the file being checked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceRequirements {
    /// The original text and its comments suffice.
    Comments,
    /// Extract declarations too when the language provides them.
    CommentsAndDeclarations,
    /// Read source text and available declarations even in formats without comments.
    SourceAndDeclarations,
    /// A Markdown or plain text document with optional Markdown directives.
    Document,
}

/// Typed authoring contract; serialized options stop at this boundary.
/// A factory's associated prepared type fixes its input stage at compile time.
///
/// ```compile_fail
/// use omnicaliber_core::{execution::rule_executor::PreparedProse, rule_definition::PreparedSuppressionFinalizer};
/// fn prose_factory() -> Result<PreparedProse, String> {
///     Ok(PreparedSuppressionFinalizer)
/// }
/// ```
pub trait RuleDefinition: Send + Sync + 'static {
    /// Set after reviewing representative findings and documenting limitations.
    const STABLE: bool = false;
    /// Team or individual responsible for ongoing review.
    const MAINTAINER: &'static str = "OmniCaliber";
    /// Original contributor or upstream source, independent of the current suite.
    const ATTRIBUTION: &'static str = "OmniCaliber";
    /// One writing instruction. Only numeric and boolean option slots are supported.
    const GUIDANCE: Option<&'static str> = None;
    /// The host skips declarations only when every linked-source rule opts out.
    const SOURCE_REQUIREMENTS: SourceRequirements = SourceRequirements::CommentsAndDeclarations;
    /// Distinct peers for inventory comparisons, separate from directive reads.
    fn comparison_limit(_options: &Self::Options) -> Option<usize> {
        None
    }
    /// Exact checkout paths this rule can read as UTF-8 without a format provider.
    fn text_inputs(_options: &Self::Options) -> Vec<String> {
        Vec::new()
    }
    /// Target-neutral options with defaults and structural schema derived together.
    type Options: DeserializeOwned
        + Serialize
        + schemars::JsonSchema
        + Clone
        + Send
        + Sync
        + 'static;
    /// A typed stage adapter fixes the supported input shape at compile time.
    type Prepared: PreparedExecutor;
    /// Shared occurrence policy registered independently of evaluator construction.
    #[must_use]
    fn occurrence_policy() -> Option<&'static OccurrencePolicy> {
        None
    }
    /// Authoritative rule metadata.
    fn metadata() -> Metadata;
    /// Refine service requirements from already validated effective options.
    fn metadata_for(_options: &Self::Options) -> Metadata {
        Self::metadata()
    }
    /// Validate relationships beyond structural JSON Schema constraints.
    ///
    /// # Errors
    /// Rejects semantically invalid options independently of evaluator availability.
    fn validate(options: &mut Self::Options) -> Result<(), String>;
    /// Supply a run-specific evaluator when the rule needs reference text.
    fn reference(_options: &Self::Options) -> Option<Binding> {
        None
    }
    /// Construct the typed executor once for effective settings.
    ///
    /// # Errors
    /// Reports preparation failures before artifact evaluation.
    fn prepare(options: Self::Options) -> Result<Self::Prepared, String>;
}

/// Explicit execution availability, independent of option validation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Availability {
    /// This host can prepare the evaluator.
    Available,
    /// This host cannot provide the declared input or services.
    Unavailable(String),
}

type Prepare = Arc<dyn Fn() -> Result<Executor, String> + Send + Sync>;
type Parse = fn(Value) -> Result<ParsedRule, String>;
struct ParsedRule {
    options: Value,
    validate: Box<dyn FnOnce() -> Result<ValidatedRule, String> + Send + Sync>,
}
/// Normalized options bound to their typed preparation function.
#[derive(Clone)]
pub struct ValidatedRule {
    pub(crate) comparison_limit: Option<usize>,
    text_inputs: Arc<[String]>,
    options: Value,
    metadata: Metadata,
    prepare: Prepare,
    reference: Option<Binding>,
}
impl ValidatedRule {
    /// Effective values including typed defaults.
    #[must_use]
    pub fn options(&self) -> &Value {
        &self.options
    }
}

/// Target-neutral definition plus a typed factory adapter.
#[derive(Clone)]
pub struct Descriptor {
    provenance: Provenance,
    pub(crate) source_requirements: SourceRequirements,
    pub(crate) guidance: Option<&'static str>,
    metadata: Metadata,
    schema: Value,
    schema_validator: Arc<OnceLock<Result<Arc<jsonschema::Validator>, String>>>,
    availability: Availability,
    parse: Parse,
    supports: fn(Analysis) -> bool,
    asynchronous: bool,
    occurrence_policy: Option<&'static OccurrencePolicy>,
    consumes_occurrences: bool,
    reads_other_files: bool,
}
/// Catalog information that can change without changing a rule's identity.
#[derive(Clone, Copy, Debug)]
pub struct Provenance {
    /// Owning suite from the generated registration.
    pub suite: &'static str,
    /// Whether the rule has completed preview.
    pub stable: bool,
    /// Current review owner.
    pub maintainer: &'static str,
    /// Original contributor or source.
    pub attribution: &'static str,
}
impl Provenance {
    /// Maturity label shared by the catalogs and reference.
    #[must_use]
    pub const fn maturity(self) -> &'static str {
        if self.stable { "stable" } else { "preview" }
    }
}

impl std::fmt::Debug for Descriptor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Descriptor")
            .field("metadata", &self.metadata)
            .field("availability", &self.availability)
            .finish_non_exhaustive()
    }
}
impl Descriptor {
    /// Generate an adapter from one authoritative declaration.
    #[must_use]
    pub fn of<D: RuleDefinition>() -> Self {
        let metadata = D::metadata();
        let availability = if cfg!(target_arch = "wasm32") && !metadata.available_in_browser {
            Availability::Unavailable(
                "this analysis or host service is unavailable in the browser".into(),
            )
        } else {
            Availability::Available
        };
        Self {
            metadata,
            provenance: Provenance {
                suite: "custom",
                stable: D::STABLE,
                maintainer: D::MAINTAINER,
                attribution: D::ATTRIBUTION,
            },
            guidance: D::GUIDANCE,
            source_requirements: D::SOURCE_REQUIREMENTS,
            schema: schemars::schema_for!(D::Options).to_value(),
            schema_validator: Arc::default(),
            availability,
            parse: parse::<D>,
            supports: D::Prepared::supports,
            asynchronous: D::Prepared::asynchronous(),
            occurrence_policy: D::occurrence_policy(),
            consumes_occurrences: D::Prepared::consumes_occurrences(),
            reads_other_files: D::Prepared::reads_other_files(),
        }
    }
    /// Assign suite membership at registration.
    #[must_use]
    pub const fn in_suite(mut self, suite: &'static str) -> Self {
        self.provenance.suite = suite;
        self
    }
    /// Origin, ownership and maturity for a catalog entry.
    #[must_use]
    pub const fn provenance(&self) -> Provenance {
        self.provenance
    }
    /// Describe a definition without constructing its evaluator.
    #[must_use]
    pub fn metadata(&self) -> &Metadata {
        &self.metadata
    }
    /// Structural options schema derived from the options type.
    #[must_use]
    pub fn options_schema(&self) -> &Value {
        &self.schema
    }
    /// Explicit target availability.
    #[must_use]
    pub fn availability(&self) -> &Availability {
        &self.availability
    }
    /// Validate and normalize options without evaluator preparation.
    ///
    /// # Errors
    /// Rejects invalid structure and semantic relationships, including disabled settings.
    pub fn validate(&self, options: Value) -> Result<ValidatedRule, String> {
        self.finish_validation(self.parse_options(options, |_, message| message)?)
    }
    fn parse_options(
        &self,
        options: Value,
        locate: impl FnOnce(&str, String) -> String,
    ) -> Result<ParsedRule, String> {
        self.validator()?.validate(&options).map_err(|error| {
            let path = error.instance_path().as_str();
            locate(
                path,
                format!("{}: options{path}: {error}", self.metadata.id),
            )
        })?;
        (self.parse)(options).map_err(|error| format!("{}: options: {error}", self.metadata.id))
    }
    fn finish_validation(&self, parsed: ParsedRule) -> Result<ValidatedRule, String> {
        let validated = (parsed.validate)()
            .map_err(|error| format!("{}: options: {error}", self.metadata.id))?;
        if validated.metadata.id != self.metadata.id {
            return Err(format!(
                "{}: effective requirements changed the definition identity",
                self.metadata.id
            ));
        }
        self.check_effective_stage(&validated.metadata)?;
        Ok(validated)
    }
    fn check_effective_stage(&self, metadata: &Metadata) -> Result<(), String> {
        if !(self.supports)(metadata.analysis)
            || (!metadata.services.is_empty() && !self.asynchronous)
        {
            return Err(format!(
                "{}: effective requirements conflict with the typed execution stage",
                self.metadata.id
            ));
        }
        check_model_services(metadata)?;
        check_locality(metadata, self.reads_other_files)
    }
    fn validator(&self) -> Result<&jsonschema::Validator, String> {
        self.schema_validator
            .get_or_init(|| {
                jsonschema::validator_for(&self.schema)
                    .map(Arc::new)
                    .map_err(|error| error.to_string())
            })
            .as_ref()
            .map(AsRef::as_ref)
            .map_err(Clone::clone)
    }
}
/// Check prerequisites for services attached to the model client.
fn check_model_services(metadata: &Metadata) -> Result<(), String> {
    if metadata.needs(RuleService::DocumentReview)
        && (!metadata.needs(RuleService::DecisionModel)
            || metadata.analysis() != Analysis::LinkedSource)
    {
        return Err(format!(
            "{}: document review requires a decision model and linked sources",
            metadata.id
        ));
    }
    if metadata.needs(RuleService::WebSearch) && !metadata.needs(RuleService::DecisionModel) {
        return Err(format!(
            "{}: web search also requires a decision model",
            metadata.id
        ));
    }
    Ok(())
}
/// Reject a default rule that some host couldn't run, or that needs settings. Nobody
/// asked for the rule by name, so its failure would look like the user's mistake.
fn check_default(descriptor: &Descriptor) -> Result<(), String> {
    let metadata = &descriptor.metadata;
    if !metadata.on_by_default {
        return Ok(());
    }
    if !descriptor.provenance.stable || descriptor.provenance.suite == "contrib" {
        return Err(format!(
            "{}: preview and contrib rules cannot be defaults",
            metadata.id
        ));
    }
    if !metadata.services.is_empty() || !metadata.available_in_browser {
        return Err(format!(
            "{}: a default rule must run in every host, without a service",
            metadata.id
        ));
    }
    descriptor
        .validate(serde_json::json!({}))
        .map(drop)
        .map_err(|error| format!("a default rule must accept empty options: {error}"))
}
/// Reject a rule that can read other files but says only the checked one matters.
/// A rule may always declare a wider locality than its stage needs.
fn check_locality(metadata: &Metadata, reads_other_files: bool) -> Result<(), String> {
    if reads_other_files && metadata.locality != Locality::Project {
        return Err(format!(
            "{}: declares `{}` locality, but its execution stage reads other files; declare `{}`",
            metadata.id,
            metadata.locality.id(),
            Locality::Project.id()
        ));
    }
    Ok(())
}
fn parse<D: RuleDefinition>(value: Value) -> Result<ParsedRule, String> {
    let mut options: D::Options =
        serde_json::from_value(value).map_err(|error| error.to_string())?;
    let normalized = serde_json::to_value(&options).map_err(|error| error.to_string())?;
    Ok(ParsedRule {
        options: normalized,
        validate: Box::new(move || {
            D::validate(&mut options)?;
            let normalized = serde_json::to_value(&options).map_err(|error| error.to_string())?;
            Ok(ValidatedRule {
                comparison_limit: D::comparison_limit(&options),
                text_inputs: D::text_inputs(&options).into(),
                options: normalized,
                metadata: D::metadata_for(&options),
                reference: D::reference(&options),
                prepare: Arc::new(move || {
                    D::prepare(options.clone()).map(PreparedExecutor::into_executor)
                }),
            })
        }),
    })
}

/// Prepared configuration retains its exact definition and immutable evaluator.
#[derive(Clone)]
pub struct ConfiguredRule {
    pub(crate) comparison_limit: Option<usize>,
    text_inputs: Arc<[String]>,
    descriptor: Arc<Descriptor>,
    metadata: Metadata,
    options: Value,
    pub(crate) executor: Executor,
    pub(crate) reference: Option<Binding>,
    pub(crate) reference_identity: Option<String>,
    derivations: Option<Arc<[&'static str]>>,
    known: Option<Arc<KnownRules>>,
    pub(crate) allow_inline_suppression: bool,
    unrequested: bool,
}
impl std::fmt::Debug for ConfiguredRule {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConfiguredRule")
            .field("id", &self.id())
            .field("options", &self.options)
            .finish_non_exhaustive()
    }
}
impl ConfiguredRule {
    /// Exact paths the rule reads as plain text, relative to the checkout.
    #[must_use]
    pub fn text_inputs(&self) -> &[String] {
        &self.text_inputs
    }

    /// Canonical identity used throughout configuration and evaluation.
    #[must_use]
    pub fn id(&self) -> &str {
        self.metadata().id()
    }
    /// Canonical identity as the typed value run results record.
    #[must_use]
    pub fn rule_id(&self) -> &RuleId {
        &self.metadata().id
    }
    /// Exact definition used for this preparation.
    #[must_use]
    pub fn descriptor(&self) -> &Descriptor {
        &self.descriptor
    }
    /// Rule-owned metadata.
    #[must_use]
    pub fn metadata(&self) -> &Metadata {
        &self.metadata
    }
    /// Effective normalized settings.
    #[must_use]
    pub fn options(&self) -> &Value {
        &self.options
    }
    /// Typed stage dispatch, independent of rule identity.
    #[must_use]
    pub fn executor(&self) -> &Executor {
        &self.executor
    }
    /// Complete dependency scope of a judgment.
    #[must_use]
    pub fn locality(&self) -> Locality {
        self.metadata().locality
    }
    /// Derivations this rule runs over, when configuration restricts its
    /// routes (ADR 0056); `None` runs it on its analysis's default route.
    #[must_use]
    pub fn derivations(&self) -> Option<&[&'static str]> {
        self.derivations.as_deref()
    }
    /// Run this rule over every route that uses only `derivations`.
    #[must_use]
    pub fn with_derivations(mut self, derivations: Vec<&'static str>) -> Self {
        self.derivations = Some(derivations.into());
        self
    }
    /// Every rule that the configuration this rule came from could name. `None`
    /// for a rule prepared without a configuration.
    #[must_use]
    pub(crate) fn known_rules(&self) -> Option<&KnownRules> {
        self.known.as_deref()
    }
    #[must_use]
    pub(crate) fn with_known_rules(mut self, known: &Arc<KnownRules>) -> Self {
        self.known = Some(Arc::clone(known));
        self
    }
    pub(crate) const fn with_inline_suppression(mut self, allow: bool) -> Self {
        self.allow_inline_suppression = allow;
        self
    }
    /// Whether the rule runs only because it's on by default: neither the
    /// configuration nor the caller names it. A host skips such a rule, and reports
    /// the skip, where it would reject a requested one.
    #[must_use]
    pub const fn unrequested(&self) -> bool {
        self.unrequested
    }
    #[must_use]
    pub(crate) const fn with_unrequested(mut self, unrequested: bool) -> Self {
        self.unrequested = unrequested;
        self
    }
    /// Let the suppression finalizer count directives that another stage used.
    /// Other rules are unchanged.
    #[must_use]
    pub(crate) fn with_other_stage(
        mut self,
        other: &Arc<crate::finding_management::unused_suppression::OtherStage>,
    ) -> Self {
        if matches!(self.executor, Executor::SuppressionFinalizer(_)) {
            self.executor = Executor::SuppressionFinalizer(Some(Arc::clone(other)));
        }
        self
    }
}

/// What the configuration behind `rules` defines. One selection prepares them
/// all, so they share it.
pub(crate) fn known_rules(rules: &[ConfiguredRule]) -> Option<&KnownRules> {
    rules.iter().find_map(ConfiguredRule::known_rules)
}

/// An immutable host assembly with a cache of immutable effective preparations.
#[derive(Clone, Default)]
pub struct Registry {
    definitions: BTreeMap<RuleId, Arc<Descriptor>>,
    configured: Arc<Mutex<BTreeMap<String, ConfiguredRule>>>,
    browser: bool,
    validated: Arc<Mutex<BTreeMap<String, ValidatedRule>>>,
}
impl Registry {
    /// Validate an entire assembly before exposing any definitions.
    ///
    /// # Errors
    /// Rejects duplicate identities, empty metadata, and invalid schemas atomically.
    pub fn new(definitions: impl IntoIterator<Item = Descriptor>) -> Result<Self, String> {
        let mut registry = Self::default();
        let mut policies = BTreeMap::<&str, &OccurrencePolicy>::new();
        for descriptor in definitions {
            let metadata = &descriptor.metadata;
            let origin = descriptor.provenance;
            if [origin.suite, origin.maintainer, origin.attribution]
                .iter()
                .any(|field| field.trim().is_empty())
            {
                return Err(format!("{}: missing rule provenance", metadata.id));
            }
            if let Some(policy) = descriptor.occurrence_policy {
                if !descriptor.consumes_occurrences {
                    return Err(format!(
                        "{}: typed evaluator cannot consume an occurrence policy",
                        metadata.id
                    ));
                }
                if policy.id.is_empty() || policy.pattern.is_empty() {
                    return Err(format!(
                        "{}: occurrence policy identity and pattern must be nonempty",
                        metadata.id
                    ));
                }
                if let Some(previous) = policies.insert(policy.id, policy)
                    && !std::ptr::eq(previous, policy)
                {
                    return Err(format!(
                        "{}: conflicting occurrence policy {}",
                        metadata.id, policy.id
                    ));
                }
            }
            if !(descriptor.supports)(metadata.analysis)
                || (!metadata.services.is_empty() && !descriptor.asynchronous)
            {
                return Err(format!(
                    "{}: typed evaluator does not implement its declared analysis and execution stage",
                    metadata.id
                ));
            }
            check_locality(metadata, descriptor.reads_other_files)?;
            if metadata
                .confidence_threshold
                .is_some_and(|threshold| !(0.0..=1.0).contains(&threshold))
            {
                return Err(format!(
                    "{}: invalid default confidence threshold",
                    metadata.id
                ));
            }
            check_model_services(metadata)?;
            if [
                metadata.docs.summary,
                metadata.docs.rationale,
                metadata.docs.fix,
                &metadata.semantics,
            ]
            .iter()
            .chain(metadata.docs.limitations)
            .any(|value| value.trim().is_empty())
            {
                return Err(format!("{}: rule metadata must not be blank", metadata.id));
            }
            descriptor
                .validator()
                .map_err(|error| format!("{}: invalid options schema: {error}", metadata.id))?;
            check_default(&descriptor)?;
            let id = metadata.id.clone();
            if registry
                .definitions
                .insert(id.clone(), Arc::new(descriptor))
                .is_some()
            {
                return Err(format!("duplicate rule definition: {id}"));
            }
        }
        Ok(registry)
    }
    /// Apply browser capability restrictions without removing metadata or validators.
    #[must_use]
    pub fn for_browser(&self) -> Self {
        let definitions = self
            .definitions
            .iter()
            .map(|(id, descriptor)| {
                let mut descriptor = (**descriptor).clone();
                if !descriptor.metadata.available_in_browser {
                    descriptor.availability = Availability::Unavailable(
                        "this analysis or host service is unavailable in the browser".into(),
                    );
                }
                (id.clone(), Arc::new(descriptor))
            })
            .collect();
        Self {
            definitions,
            configured: Arc::default(),
            browser: true,
            validated: Arc::default(),
        }
    }
    /// Catalog sorted by canonical identity, independent of composition order.
    pub fn definitions(&self) -> impl Iterator<Item = &Descriptor> {
        self.definitions.values().map(AsRef::as_ref)
    }
    /// Describe every assembled definition without constructing an evaluator.
    #[must_use]
    pub fn catalog(&self) -> Value {
        Value::Array(
            self.definitions()
                .map(|descriptor| {
                    let metadata = descriptor.metadata();
                    let availability = match descriptor.availability() {
                        Availability::Available => serde_json::json!({"available": true}),
                        Availability::Unavailable(reason) => {
                            serde_json::json!({"available": false, "reason": reason})
                        }
                    };
                    serde_json::json!({
                        "id": metadata.id(),
                        "suite": descriptor.provenance.suite,
                        "maturity": descriptor.provenance.maturity(),
                        "maintainer": descriptor.provenance.maintainer,
                        "attribution": descriptor.provenance.attribution,
                        "analysis": metadata.analysis.id(),
                        "severity": metadata.severity.id(),
                        "locality": metadata.locality.id(),
                        "supports_confidence_threshold": metadata.supports_confidence_threshold,
                        "supports_comment_bodies": metadata.supports_comment_bodies,
                        "on_by_default": metadata.on_by_default,
                        "asynchronous": descriptor.asynchronous,
                        "services": metadata.services.iter().collect::<Vec<_>>(),
                        "availability": availability,
                        "summary": metadata.docs.summary,
                        "rationale": metadata.docs.rationale,
                        "fix": metadata.docs.fix,
                        "limitations": metadata.docs.limitations,
                        "fix_safety": metadata.fix_safety,
                        "semantics": metadata.semantics,
                        "options_schema": descriptor.options_schema(),
                    })
                })
                .collect(),
        )
    }
    /// Every rule ID that this assembly or a configured plugin defines.
    pub(crate) fn known_rules(&self, plugins: Option<&crate::plugins::Plugins>) -> KnownRules {
        KnownRules::new(
            self.definitions
                .keys()
                .cloned()
                .chain(std::iter::once(RuleId::from_static(
                    crate::finding_management::suppressions::FORBIDDEN,
                ))),
            plugins.map(crate::plugins::Plugins::rule_ids),
        )
    }
    /// Find a definition without preparing it.
    #[must_use]
    pub fn get(&self, id: &str) -> Option<&Descriptor> {
        self.definitions.get(id).map(AsRef::as_ref)
    }
    /// Validate every entry independently of selection and availability.
    ///
    /// # Errors
    /// Rejects unknown identities or invalid options.
    pub fn validate(&self, id: &str, options: Value) -> Result<ValidatedRule, String> {
        self.validate_with_location(id, options, |_, message| message)
    }

    pub(crate) fn validate_with_location(
        &self,
        id: &str,
        options: Value,
        locate: impl FnOnce(&str, String) -> String,
    ) -> Result<ValidatedRule, String> {
        let descriptor = self.get(id).ok_or_else(|| format!("unknown rule: {id}"))?;
        let key = cache_key(id, &options);
        let mut cache = self
            .validated
            .lock()
            .map_err(|_| "rule validation cache poisoned")?;
        if let Some(validated) = cache.get(&key) {
            return Ok(validated.clone());
        }
        let parsed = descriptor.parse_options(options, locate)?;
        let normalized_key = cache_key(id, &parsed.options);
        if let Some(validated) = cache.get(&normalized_key).cloned() {
            cache.insert(key, validated.clone());
            return Ok(validated);
        }
        let validated = descriptor.finish_validation(parsed)?;
        cache.insert(normalized_key, validated.clone());
        cache.insert(cache_key(id, &validated.options), validated.clone());
        cache.insert(key, validated.clone());
        Ok(validated)
    }
    /// Prepare one selected rule, reusing identical immutable effective settings.
    ///
    /// # Errors
    /// Rejects unknown IDs, invalid options, unavailable execution, and preparation failures.
    pub fn configure(&self, id: &str, options: Value) -> Result<ConfiguredRule, String> {
        let id = RuleId::new(id)?;
        let descriptor = self
            .definitions
            .get(&id)
            .ok_or_else(|| format!("unknown rule: {id}"))?;
        let validated = self.validate(id.as_str(), options)?;
        if let Availability::Unavailable(reason) = &descriptor.availability {
            return Err(format!("{id}: {reason}"));
        }
        if (self.browser || cfg!(target_arch = "wasm32"))
            && !validated.metadata.available_in_browser
        {
            return Err(format!(
                "{id}: effective options require a service unavailable in the browser"
            ));
        }
        let key = cache_key(id.as_str(), &validated.options);
        let mut cache = self
            .configured
            .lock()
            .map_err(|_| "rule preparation cache poisoned")?;
        if let Some(rule) = cache.get(&key) {
            return Ok(rule.clone());
        }
        let rule = ConfiguredRule {
            descriptor: Arc::clone(descriptor),
            comparison_limit: validated.comparison_limit,
            text_inputs: validated.text_inputs,
            metadata: validated.metadata,
            options: validated.options,
            reference: validated.reference,
            reference_identity: None,
            executor: (validated.prepare)()?,
            derivations: None,
            known: None,
            allow_inline_suppression: true,
            unrequested: false,
        };
        if !rule.executor.supports(rule.metadata.analysis)
            || (!rule.metadata.services.is_empty() && !rule.executor.asynchronous())
        {
            return Err(format!(
                "{id}: evaluator does not implement its declared analysis"
            ));
        }
        check_locality(
            &rule.metadata,
            rule.reference.is_some() || rule.executor.reads_other_files(),
        )?;
        validate_occurrence_policy(&rule)?;
        cache.insert(key, rule.clone());
        Ok(rule)
    }
}

/// Prepare typed Rust options through their definition's validator.
///
/// # Errors
/// Rejects invalid settings and executable preparation failures.
pub fn configure_typed<D: RuleDefinition>(
    mut options: D::Options,
) -> Result<ConfiguredRule, String> {
    let registry = Registry::new([Descriptor::of::<D>()])?;
    let descriptor = registry
        .definitions
        .into_values()
        .next()
        .ok_or("missing typed rule definition")?;
    D::validate(&mut options)
        .map_err(|error| format!("{}: options: {error}", descriptor.metadata.id))?;
    let metadata = D::metadata_for(&options);
    descriptor.check_effective_stage(&metadata)?;
    if let Availability::Unavailable(reason) = descriptor.availability() {
        return Err(format!("{}: {reason}", metadata.id));
    }
    if metadata.id != descriptor.metadata.id {
        return Err("effective requirements changed the definition identity".into());
    }
    if cfg!(target_arch = "wasm32") && !metadata.available_in_browser {
        return Err(format!(
            "{}: effective options require an unavailable browser service",
            metadata.id
        ));
    }
    let normalized = serde_json::to_value(&options).map_err(|error| error.to_string())?;
    let comparison_limit = D::comparison_limit(&options);
    let text_inputs = D::text_inputs(&options).into();
    let reference = D::reference(&options);
    let executor = D::prepare(options)?.into_executor();
    if !executor.supports(metadata.analysis)
        || (!metadata.services.is_empty() && !executor.asynchronous())
    {
        return Err(format!(
            "{}: evaluator does not implement its declared analysis",
            metadata.id
        ));
    }
    check_locality(
        &metadata,
        reference.is_some() || executor.reads_other_files(),
    )?;
    let rule = ConfiguredRule {
        comparison_limit,
        text_inputs,
        reference,
        reference_identity: None,
        descriptor,
        metadata,
        options: normalized,
        executor,
        derivations: None,
        known: None,
        allow_inline_suppression: true,
        unrequested: false,
    };
    validate_occurrence_policy(&rule)?;
    Ok(rule)
}

impl std::fmt::Debug for Registry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Registry")
            .field("definitions", &self.definitions)
            .field("browser", &self.browser)
            .finish_non_exhaustive()
    }
}

fn validate_occurrence_policy(rule: &ConfiguredRule) -> Result<(), String> {
    let actual = match &rule.executor {
        Executor::Prose(check) => check.occurrence_policy(),
        _ => None,
    };
    let matches = match (rule.descriptor.occurrence_policy, actual) {
        (None, None) => true,
        (Some(declared), Some(actual)) => std::ptr::eq(declared, actual),
        _ => false,
    };
    if matches {
        Ok(())
    } else {
        Err(format!(
            "{}: prepared evaluator differs from its declared occurrence policy",
            rule.id()
        ))
    }
}

fn cache_key(id: &str, options: &Value) -> String {
    fn ordered(value: &Value) -> Value {
        match value {
            Value::Object(values) => {
                let sorted: BTreeMap<_, _> = values
                    .iter()
                    .map(|(key, value)| (key.clone(), ordered(value)))
                    .collect();
                Value::Object(sorted.into_iter().collect())
            }
            Value::Array(values) => Value::Array(values.iter().map(ordered).collect()),
            other => other.clone(),
        }
    }
    format!("{id}:{}", ordered(options))
}
