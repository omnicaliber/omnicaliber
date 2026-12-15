//! Decides which rules a file's conceptual type lets run (ADR 0026).
//!
//! Every rule that reads the file itself goes through one gate, whether it's
//! built in or comes from a plugin. Rules that read images from inside a
//! document don't, because each image has its own type.
use super::{
    run_results::{RunReport, SkippedRule},
    views::{self, FileInput, HostServices},
};
use crate::{
    artifacts::markdown,
    classify::{self, ArtifactSignals, Modality},
    config::{FacetPlan, NamespacePlan, ScopedConfig, Selected},
    decisions::OpenRouter,
    extractors::ConfiguredPrograms,
    facet::Facets,
    formats::Format,
    rule_id::RuleId,
    rules::Rule,
};
use futures_util::future::BoxFuture;
use std::{collections::BTreeMap, path::Path, sync::Arc};

type Connection = Result<OpenRouter, String>;

/// A decision model that connects when a file's type first depends on it, so a
/// run whose signals decide every type needs no credential. Clones share one
/// connection.
#[derive(Clone)]
pub struct DeferredModel {
    connect: Arc<dyn Fn() -> BoxFuture<'static, Connection> + Send + Sync>,
    connection: Arc<tokio::sync::OnceCell<Connection>>,
    artifact: Option<String>,
}

impl DeferredModel {
    /// Call `connect` at most once, and keep its failure as well as its client.
    pub fn new(
        connect: impl Fn() -> BoxFuture<'static, Result<OpenRouter, String>> + Send + Sync + 'static,
    ) -> Self {
        Self {
            connect: Arc::new(connect),
            connection: Arc::default(),
            artifact: None,
        }
    }

    /// Attribute the requests of this clone to a file.
    #[must_use]
    pub fn with_artifact(mut self, artifact: impl Into<String>) -> Self {
        self.artifact = Some(artifact.into());
        self
    }

    /// The connected client.
    ///
    /// # Errors
    /// Repeats the reason that the first connection failed.
    pub async fn client(&self) -> Result<OpenRouter, String> {
        let client = self
            .connection
            .get_or_init(|| (self.connect)())
            .await
            .clone()?;
        Ok(match &self.artifact {
            Some(artifact) => client.with_artifact(artifact.clone()),
            None => client,
        })
    }
}

/// The configuration that decides a file's type.
#[derive(Clone, Copy)]
pub struct FileTypes<'a> {
    /// Declares the types and the rules that need them.
    pub config: &'a ScopedConfig,
    /// The absolute path that overrides and path signals match; absent for
    /// standard input.
    pub path: Option<&'a Path>,
    /// What [`type_gate`] returned, when the host already called it.
    pub gate: Option<&'a TypeGate>,
}

/// The rules that a file's type keeps from running.
#[derive(Clone, Debug, Default)]
pub struct TypeGate {
    /// Rules for files of another type.
    pub skipped: Vec<SkippedRule>,
    /// Rules whose type couldn't be decided, and why.
    pub failed: Vec<(RuleId, String)>,
    /// The rules in `failed` whose type only a model could decide, when the host
    /// connected none.
    unclassified: Vec<RuleId>,
    /// The host doesn't show `skipped`, so it can't explain why nothing read the file.
    pub(super) unshown: bool,
}

/// Why a run without a model leaves out a rule whose type only a model could decide.
pub const NEEDS_CLASSIFIER: &str =
    "only a decision model can tell whether the file has the type that the rule needs";

impl TypeGate {
    /// Whether the rule can run on the file.
    #[must_use]
    pub fn admits(&self, rule: &RuleId) -> bool {
        !self.failed.iter().any(|(failed, _)| failed == rule)
            && !self.skipped.iter().any(|skip| skip.rule == rule.as_str())
    }

    /// The rules of `selected` that can run. Those that failed are left out, so
    /// a directive that might hide one of their findings isn't judged.
    #[must_use]
    pub fn narrow(&self, selected: &Selected) -> Selected {
        let failed = self.failed.iter().map(|(rule, _)| rule);
        Selected {
            builtin: selected
                .builtin
                .iter()
                .filter(|rule| self.admits(rule.rule_id()))
                .cloned()
                .collect(),
            workers: selected
                .workers
                .iter()
                .filter(|rule| self.admits(rule.id()))
                .cloned()
                .collect(),
            // These rules ran already, and `requires` doesn't apply to them.
            file_sets: selected.file_sets.clone(),
            left_out: selected.left_out.iter().chain(failed).cloned().collect(),
            unread_is_reported: selected.unread_is_reported || !self.skipped.is_empty(),
        }
    }

    /// Skip the rules that failed only for want of a model, and return them, so that
    /// the host doesn't judge directives that name them.
    pub(super) fn skip_unclassified(&mut self) -> Vec<RuleId> {
        let rules = std::mem::take(&mut self.unclassified);
        self.failed.retain(|(rule, _)| !rules.contains(rule));
        self.skipped.extend(rules.iter().map(|rule| SkippedRule {
            rule: rule.to_string(),
            reason: NEEDS_CLASSIFIER.into(),
        }));
        rules
    }

    /// The built-in rules that the type lets run.
    pub(super) fn admitted(&self, rules: &[Rule]) -> Vec<Rule> {
        rules
            .iter()
            .filter(|rule| self.admits(rule.rule_id()))
            .cloned()
            .collect()
    }

    /// Add the rules that didn't run to the report of those that did.
    pub(super) fn record(&self, mut report: RunReport) -> RunReport {
        for (rule, message) in &self.failed {
            report = report.combine(RunReport::not_run("<input>", [rule.clone()], message));
        }
        report.record_skipped("<input>", self.skipped.iter().cloned());
        report
    }
}

/// Classify a file and find the rules that its type keeps from running. Signals
/// decide first. The model decides the rest, through `services.provider` or else
/// `services.classifier`.
///
/// # Errors
/// Reports an invalid facet configuration. Without a model, or when one fails,
/// only the rules that need the undecided type fail.
pub async fn type_gate(
    types: FileTypes<'_>,
    format: Format,
    input: FileInput<'_>,
    rules: &Selected,
    services: HostServices<'_>,
) -> Result<TypeGate, String> {
    // A worker that can't start fails for that reason, whatever the type.
    let blocked = services
        .plugins
        .is_none_or(|host| matches!(host.programs(), ConfiguredPrograms::Blocked { .. }));
    let ids: Vec<&str> = rules
        .builtin
        .iter()
        .filter(|rule| views::reads_file(format, rule))
        .map(Rule::id)
        .chain(
            rules
                .workers
                .iter()
                .filter(|_| !blocked)
                .map(|rule| rule.id().as_str()),
        )
        .collect();
    let plan = types.config.facet_plan(types.path)?.for_rules(&ids);
    if plan.is_empty() {
        return Ok(TypeGate::default());
    }
    let relative = types.path.and_then(|path| types.config.relative(path));
    let (facets, undecided) = decide(&plan, relative.as_deref(), format, input, services).await;
    let mut gate = TypeGate::default();
    for (id, required) in plan.requires() {
        match undecided.get(required.namespace()) {
            _ if facets.satisfies(required) => {}
            // An estimate counts the rule, because the model might admit it.
            Some(Undecided::Planned) => {}
            Some(Undecided::Failed(reason)) => {
                gate.failed.push((RuleId::new(id)?, reason.clone()));
            }
            Some(Undecided::NoModel(reason)) => {
                let rule = RuleId::new(id)?;
                gate.unclassified.push(rule.clone());
                gate.failed.push((rule, reason.clone()));
            }
            None => gate.skipped.push(SkippedRule {
                rule: id.clone(),
                reason: format!("applies only to files of type {required}"),
            }),
        }
    }
    Ok(gate)
}

/// Why a namespace has no type yet.
enum Undecided {
    /// Planning asks the model nothing.
    Planned,
    Failed(String),
    /// Only a model could decide, and the host connected none.
    NoModel(String),
}

/// Whether classifying into this namespace can ask the model.
pub(super) fn asks_model(plan: &NamespacePlan) -> bool {
    !plan.question.trim().is_empty()
}

/// What the model reads to decide a file's type, or why it can't.
fn classified_content(
    source: Option<&str>,
    bytes: Option<&[u8]>,
    format: Format,
    front_matter: Option<&markdown::FrontMatter>,
) -> Result<Modality, &'static str> {
    match (source, bytes) {
        (Some(source), _) => {
            let (header, body) = front_matter
                .and_then(|fields| source.split_at_checked(fields.span.end))
                .map_or((None, source), |(header, body)| (Some(header), body));
            Ok(Modality::Prose(classify::prose_slice(header, None, body)))
        }
        (None, Some(bytes)) if format == Format::Image => {
            crate::visual::Image::from_png(bytes.to_vec())
                .map(|image| Modality::image(image.png()))
                .map_err(|_| "needs a PNG image to classify; add a signal for this file")
        }
        _ => Err("needs text to classify; add a signal for this file"),
    }
}

async fn decide(
    plan: &FacetPlan,
    relative: Option<&Path>,
    format: Format,
    input: FileInput<'_>,
    services: HostServices<'_>,
) -> (Facets, BTreeMap<String, Undecided>) {
    let bytes = match input {
        FileInput::Bytes(bytes) => Some(bytes),
        FileInput::Capture(_) => None,
    };
    let source = bytes
        .filter(|_| format.is_text())
        .and_then(|bytes| std::str::from_utf8(bytes).ok());
    let document = source.and_then(|source| match format {
        Format::Markdown => Some(
            markdown::Document::parse_with_front_matter(source).map_err(|error| error.to_string()),
        ),
        Format::Mdx => {
            Some(markdown::Document::parse_mdx(source).map_err(|error| error.to_string()))
        }
        _ => None,
    });
    let (document, unreadable) = match document.transpose() {
        Ok(document) => (document, None),
        Err(error) => (None, Some(error)),
    };
    let front_matter = document.as_ref().and_then(markdown::Document::front_matter);
    let signals = ArtifactSignals {
        front_matter_type: front_matter
            .and_then(|fields| fields.get("type"))
            .and_then(|node| node.as_str()),
        relative_path: relative,
        filename: relative
            .and_then(Path::file_name)
            .and_then(std::ffi::OsStr::to_str),
    };
    let mut facets = Facets::new();
    let mut undecided = BTreeMap::new();
    let mut open = Vec::new();
    for (namespace, settings) in plan.namespaces() {
        if let Some(facet) = classify::deterministic(settings, &signals) {
            facets.insert(facet);
        } else if let Some(error) = unreadable
            .as_ref()
            .filter(|_| settings.signals.iter().any(|s| !s.front_matter.is_empty()))
        {
            // The file might declare a type, which would override the model.
            let reason =
                format!("conceptual type '{namespace}' is unknown: cannot read the file: {error}");
            undecided.insert(namespace.clone(), Undecided::Failed(reason));
        } else if asks_model(settings) {
            open.push((namespace, settings));
        }
    }
    if open.is_empty() {
        return (facets, undecided);
    }
    let content = classified_content(source, bytes, format, front_matter);
    let client = match &content {
        Ok(_) => services.classifier_client(bytes).await,
        Err(_) => None,
    };
    for (namespace, settings) in open {
        let outcome = match (&content, &client) {
            (Err(reason), _) => Err(format!("conceptual type '{namespace}' {reason}")),
            (_, Some(Err(reason))) => Err(format!(
                "conceptual type '{namespace}' needs model classification: {reason}"
            )),
            (Ok(content), client) => {
                let provider = client.as_ref().and_then(|client| client.as_ref().ok());
                classify::classify_namespace(namespace, settings, &signals, content, provider)
                    .await
                    .map_err(|error| error.to_string())
            }
        };
        let planning = matches!(&client, Some(Ok(client)) if client.planning());
        let reason = match outcome {
            Ok(Some(facet)) => {
                facets.insert(facet);
                continue;
            }
            Ok(None) if planning => {
                undecided.insert(namespace.clone(), Undecided::Planned);
                continue;
            }
            Ok(None) => format!("conceptual type '{namespace}' got no answer from the model"),
            Err(reason) => reason,
        };
        let reason = if content.is_ok() && client.is_none() {
            Undecided::NoModel(reason)
        } else {
            Undecided::Failed(reason)
        };
        undecided.insert(namespace.clone(), reason);
    }
    (facets, undecided)
}
