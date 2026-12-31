//! One entry point that runs every view a file's rules need (ADR 0055).
//!
//! [`crate::formats`] registers each format's native views and the derivations
//! between formats. A derived artifact is identified by the derivation that
//! produced it, not only by its media type: a rendered PDF page and an
//! embedded figure are both PNG images with different provenance. This module
//! routes each rule to a view, runs each derivation at most once per file, and
//! returns one report. Routes that start from the same image derivation share
//! its extraction, so OCR over an extracted image and pixel checks on it read
//! the same candidates. A
//! route whose extractor is missing or whose input fails to load fails only its
//! own rules; the other routes' findings stay in the report. Backends come from
//! the configuration's [`Extractors`] (ADR 0056), and a rule's `derivations`
//! choose its routes.
use super::{
    ProjectRelationships, Services, WorkerInputs,
    file_type::{DeferredModel, FileTypes, TypeGate, asks_model, type_gate},
    input::{InputDocument, failed_input, one_front_matter_failure, parse_text, unreadable},
    linked_source::{self, LinkedInputs},
    run_results::{
        ArtifactAccumulator, Failure, LinkCheck, LinkChecks, LinkOutcome, OutcomeStatus, RunReport,
        SkippedRule, TargetOutcome,
    },
    source_text::{self, StageResult, share_directives},
    worker_stage::ViewDirectives,
};
use crate::{
    artifacts::{
        evidence::{self, Snapshot},
        prose::ProseView,
        structured,
        text::{ProseArtifact, SourceIndex, TextSource},
        website,
    },
    cancellation::Cancellation,
    config::Selected,
    decisions::OpenRouter,
    extractors::Extractors,
    finding_management::unused_suppression::OtherStage,
    formats::{Derivation, Format, Route, Service, View},
    ocr::OcrBackend,
    plugins::{AdaptedView, Host},
    references::{
        ArtifactRef, DocumentResolver, ReferenceIndex, ReferenceKind, ReferenceOverlay,
        ReferenceResolver, Resolution,
    },
    relationships::supersession::SupersessionOverlay,
    rule_id::RuleId,
    rules::Rule,
};
use std::{collections::BTreeMap, path::Path};

/// Services a host supplies to a file's routes. Without extractors, every
/// route through a derivation is unavailable.
#[derive(Clone, Copy, Default)]
pub struct HostServices<'a> {
    /// Optional model provider, including planning and accounting state.
    pub provider: Option<&'a OpenRouter>,
    /// Connects a model for classification alone, when `provider` is absent.
    pub classifier: Option<&'a DeferredModel>,
    /// Optional URL retrieval backend and its managed cache.
    pub urls: Option<&'a crate::url_fetch::UrlRetrieval>,
    /// Optional GitHub issue-state lookups and their managed cache.
    pub issues: Option<&'a crate::issue_state::IssueStates>,
    /// Configured extractors, absent where the host runs no subprocesses.
    pub extractors: Option<&'a Extractors>,
    /// The configuration's plugins, whose adapters read configured formats.
    pub plugins: Option<&'a Host>,
}

impl HostServices<'_> {
    /// The model that classifies content, which reads `bytes`. `None` means that
    /// the host offers none.
    pub(super) async fn classifier_client(
        &self,
        bytes: Option<&[u8]>,
    ) -> Option<Result<OpenRouter, String>> {
        let client = match (self.provider, self.classifier) {
            (Some(provider), _) => Ok(provider.clone()),
            (None, Some(deferred)) => deferred.client().await,
            (None, None) => return None,
        };
        Some(client.map(|client| match bytes {
            Some(bytes) => client.with_source(bytes),
            None => client,
        }))
    }

    /// Why a derivation can't run here, if it can't.
    fn unavailable(&self, derivation: &Derivation) -> Option<String> {
        match self.extractors {
            None => Some("the host runs no extractors".into()),
            Some(extractors) => extractors.unavailable(derivation.name),
        }
    }

    /// Why a route can't run here, if it can't.
    fn blocked(&self, route: &Route, format: Format) -> Option<String> {
        if let Format::Configured(id) = format {
            return match self.plugins {
                None => Some("the host runs no plugins".into()),
                Some(plugins) => plugins.adapter_unavailable(id),
            };
        }
        route
            .derivations
            .iter()
            .find_map(|derivation| self.unavailable(derivation))
    }
}

/// File content as the host loaded it.
#[derive(Clone, Copy)]
pub enum FileInput<'a> {
    /// The file's bytes, for every format with a file representation.
    Bytes(&'a [u8]),
    /// A captured website, which is a directory rather than one file.
    Capture(&'a website::Document),
}

impl<'a> FileInput<'a> {
    fn bytes(self) -> Option<&'a [u8]> {
        match self {
            Self::Bytes(bytes) => Some(bytes),
            Self::Capture(_) => None,
        }
    }
}

/// Project inventory for project-relationship rules (ADR 0050). Core extracts
/// the document's reference overlay from its Markdown view.
#[derive(Clone, Copy)]
pub struct ProjectInputs<'a> {
    /// The document's place in the inventory; absent when no declared project
    /// contains it, so project-relationship rules report an execution failure.
    pub target: Option<&'a ArtifactRef>,
    /// Lookup and reference extraction over the declared inventory.
    pub index: &'a ReferenceIndex,
    /// Identity of the project declarations and resolved roots.
    pub configuration: &'a str,
    /// Declared whole supersession among typed records, when configured.
    pub supersession: Option<&'a SupersessionOverlay>,
}

/// One file to evaluate.
pub struct FileRequest<'a> {
    /// The file's format, which selects its routes.
    pub format: Format,
    /// Loaded content.
    pub input: FileInput<'a>,
    /// Selected rules; each runs on the routes its derivations allow.
    pub rules: &'a [Rule],
    /// Field selection for structured records and Markdown frontmatter.
    pub selection: &'a structured::CompiledSelection,
    /// Decides which rules the conceptual type of the file, and of each image
    /// inside it, lets run. Without it, `requires` has no effect.
    pub types: Option<FileTypes<'a>>,
    /// Project inventory when the host loaded one, or why it could not build it.
    /// A failure reaches only the rules that read project relationships.
    pub project: Option<Result<ProjectInputs<'a>, &'a str>>,
    /// What the linked-source rules read beside the file, or why the host can't
    /// supply it. Without it, each of those rules fails.
    pub linked: Option<Result<LinkedInputs<'a>, &'a str>>,
    /// Worker rules to run beside the built-in ones.
    pub workers: Option<WorkerInputs<'a>>,
    /// What the rules that compare files found in this file, when the host ran them.
    pub file_sets: Option<&'a super::file_sets::FileSetResult>,
    /// Rules that apply to the file but that the host won't run, so a bare
    /// directive that might hide their findings isn't reported as unused.
    pub left_out: &'a [RuleId],
    /// Whether the host reports a skipped rule, which tells the user that nothing
    /// read the file's views. Malformed input is then a failure only if another
    /// rule reads them.
    pub unread_is_reported: bool,
}

/// Reject rules that no route from `format` can evaluate, before any input
/// loads. Linked-source rules use no route, so [`lint_file`] reports one that
/// can't run.
///
/// # Errors
/// Names the first rule or derivation chain that cannot run.
pub fn validate(format: Format, rules: &[Rule], fields_selected: bool) -> Result<(), String> {
    let linked = linked_source::select(format, rules);
    let routed: Vec<_> = rules.iter().filter(|rule| !linked(rule)).cloned().collect();
    for (route, selected) in plan(format, &routed)? {
        if let Some(missing) = unadapted(&route) {
            return Err(format!(
                "{} needs {}; core has no {missing} adapter yet",
                selected[0].id(),
                route.describe(format),
            ));
        }
        if let Some(kind) = route.input_kind(format) {
            super::applicability::Runner::asynchronous(kind)
                .validate(&selected, fields_selected)
                .map_err(|error| error.to_string())?;
        }
        if route.view == View::Comments {
            super::comments::validate_rules(&selected)?;
        }
    }
    Ok(())
}

/// A selected rule that has nothing to check in a format.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Inapplicable {
    /// The rule to leave out.
    pub rule: crate::rule_id::RuleId,
    /// Why it can't check the format.
    pub reason: String,
}

impl From<Inapplicable> for SkippedRule {
    fn from(skip: Inapplicable) -> Self {
        Self {
            rule: skip.rule.to_string(),
            reason: skip.reason,
        }
    }
}

/// Find the rules that can't check a `format` file, so a host that covers many
/// files can leave them out and run the rest. [`lint_file`] itself stays
/// strict: it reports a rule that the host should have left out.
///
/// `path` is absent for standard input. Linked-source rules can't check that,
/// because links resolve against the file's path.
///
/// # Errors
/// Reports a rule whose `derivations` name a route from `format` that can't
/// run, and a route that core has no adapter for. Skipping either would hide
/// work that the caller expects.
pub fn inapplicable(
    format: Format,
    path: Option<&Path>,
    rules: &[Rule],
    fields_selected: bool,
) -> Result<Vec<Inapplicable>, String> {
    let mut skipped = Vec::new();
    let mut kept = Vec::new();
    let linked = linked_source::select(format, rules);
    let applicable = rules.iter().any(|rule| {
        linked_source::reads(rule)
            && linked_source::rejection(rule.descriptor().source_requirements, format, path)
                .is_none()
    });
    for rule in rules {
        let reason = if linked_source::reads(rule) {
            linked_source::rejection(rule.descriptor().source_requirements, format, path)
                .map(str::to_owned)
        } else if applicable && linked(rule) {
            None
        } else {
            rejection(format, rule, fields_selected)
        };
        match reason {
            Some(reason) if !names_route_from(format, rule) => skipped.push(Inapplicable {
                rule: rule.rule_id().clone(),
                reason,
            }),
            _ => kept.push(rule.clone()),
        }
    }
    validate(format, &kept, fields_selected)?;
    Ok(skipped)
}

/// Why no route from `format` can evaluate `rule`, if none can. Routes without
/// an adapter are left to [`validate`].
fn rejection(format: Format, rule: &Rule, fields_selected: bool) -> Option<String> {
    let Ok(planned) = plan(format, std::slice::from_ref(rule)) else {
        return Some(no_route(format, rule));
    };
    planned
        .iter()
        .filter(|(route, _)| unadapted(route).is_none())
        .find_map(|(route, selected)| {
            super::applicability::Runner::asynchronous(route.input_kind(format)?)
                .validate(selected, fields_selected)
                .err()
                .map(|error| error.reason)
                .or_else(|| {
                    (route.view == View::Comments && !rule.metadata().supports_comment_bodies)
                        .then_some("does not check code comments".into())
                })
        })
        .map(std::borrow::Cow::into_owned)
}

/// Whether the rule's `derivations` setting names one that starts from `format`.
fn names_route_from(format: Format, rule: &Rule) -> bool {
    rule.derivations().is_some_and(|accepted| {
        accepted.iter().any(|name| {
            crate::formats::derivation(name).is_some_and(|derivation| derivation.from == format)
        })
    })
}

fn no_route(format: Format, rule: &Rule) -> String {
    let restriction = rule
        .derivations()
        .filter(|_| names_route_from(format, rule))
        .map(|accepted| format!(" through [{}]", accepted.join(", ")))
        .unwrap_or_default();
    format!(
        "no {} view or derivation{restriction} provides the {} analysis",
        format.name(),
        rule.metadata().analysis().id()
    )
}

/// Group rules by route, in first-use order. A rule whose `derivations` name
/// one starting from `format` joins every route built only from them; any
/// other rule joins its analysis's default route, so a PDF-only list leaves
/// DOCX and image files on their defaults. A rule no route reaches joins the
/// file's first native view, whose applicability check names the gap.
fn plan(format: Format, rules: &[Rule]) -> Result<Vec<(Route, Vec<Rule>)>, String> {
    let fallback = format
        .views()
        .iter()
        .find(|view| **view != View::SourceText)
        .map(|view| Route {
            derivations: Vec::new(),
            view: *view,
        });
    let mut planned: Vec<(Route, Vec<Rule>)> = Vec::new();
    if (format.views().contains(&View::Document) || rules.is_empty())
        && let Some(route) = &fallback
    {
        // Malformed input is never a clean pass, so a text file always parses,
        // and any file parses when no rule would otherwise open it.
        planned.push((route.clone(), Vec::new()));
    }
    for rule in rules {
        let analysis = rule.metadata().analysis();
        let accepted = rule
            .derivations()
            .filter(|_| names_route_from(format, rule));
        let routes = match accepted {
            Some(accepted) => format.routes(analysis, accepted),
            None => format.route(analysis).into_iter().collect(),
        };
        let routes = if routes.is_empty() {
            vec![
                fallback
                    .clone()
                    .ok_or_else(|| format!("{}: {}", rule.id(), no_route(format, rule)))?,
            ]
        } else {
            routes
        };
        for route in routes {
            match planned.iter_mut().find(|(known, _)| *known == route) {
                Some((_, selected)) => selected.push(rule.clone()),
                None => planned.push((route, vec![rule.clone()])),
            }
        }
    }
    Ok(planned)
}

/// Whether the selection can complete without consulting media evidence.
/// A file-set rule runs once for the project and reads only its members.
/// Extracted text has no suppression comments. A route through embedded
/// images still needs the container to enumerate its targets.
#[must_use]
pub fn skips_media(
    format: Format,
    target: &super::run::SelectedInput,
    sets: &super::file_sets::DueFileSets,
) -> bool {
    let selected = &target.rules;
    if !selected.workers.is_empty()
        || target
            .input
            .path()
            .is_some_and(|path| sets.rules.iter().any(|rule| rule.holds(path)))
    {
        return false;
    }
    if selected.builtin.is_empty() {
        return selected.unread_is_reported;
    }
    plan(format, &selected.builtin).is_ok_and(|routes| {
        routes
            .iter()
            .all(|(route, rules)| needs_no_extraction(format, route, rules))
    })
}

fn needs_no_extraction(format: Format, route: &Route, rules: &[Rule]) -> bool {
    let extracted = !route.derivations.is_empty() || matches!(format, Format::Configured(_));
    extracted && !from_images(route) && route.view == View::MappedProse && !reads_prose(rules)
}

/// Whether the rule reads the file itself. Otherwise it reads only images from
/// inside the file, and each image has its own type.
pub(super) fn reads_file(format: Format, rule: &Rule) -> bool {
    plan(format, std::slice::from_ref(rule)).map_or(true, |planned| {
        planned
            .iter()
            .any(|(route, rules)| !rules.is_empty() && !from_images(route))
    })
}

/// Whether a route starts from images inside the file.
fn from_images(route: &Route) -> bool {
    route.derivations.first().is_some_and(images_from)
}

/// [`plan`] without the rules that the file's type keeps from reading it. Text
/// files keep an empty document route, so malformed input is still reported.
fn admitted(
    format: Format,
    rules: &[Rule],
    gate: &TypeGate,
) -> Result<Vec<(Route, Vec<Rule>)>, String> {
    let mut planned = plan(format, rules)?;
    for (_, rules) in planned.iter_mut().filter(|(route, _)| !from_images(route)) {
        rules.retain(|rule| gate.admits(rule.rule_id()));
    }
    planned.retain(|(route, rules)| {
        !rules.is_empty() || route.view == View::Document && route.derivations.is_empty()
    });
    if planned.is_empty() {
        return plan(format, &[]);
    }
    Ok(planned)
}

/// The derivation core has no adapter for along `route`, if any. Image
/// extraction feeds pixels directly or OCR per image; text extraction and OCR
/// of a whole file feed mapped prose.
fn unadapted(route: &Route) -> Option<&'static str> {
    let runs = match (route.derivations.as_slice(), route.view) {
        ([], _) => true,
        ([images], View::Pixels) => images_from(images),
        ([text], View::MappedProse) => text_from(text),
        ([images, ocr], View::MappedProse) => images_from(images) && ocr.service == Service::Ocr,
        _ => false,
    };
    if runs {
        return None;
    }
    route
        .derivations
        .iter()
        .find(|derivation| !images_from(derivation) && !text_from(derivation))
        .or(route.derivations.last())
        .map(|derivation| derivation.name)
}

/// Whether core adapts `derivation`'s output to mapped prose.
fn text_from(derivation: &Derivation) -> bool {
    matches!(
        derivation.service,
        Service::PdfText | Service::Ocr | Service::DocumentText | Service::Transcription
    )
}

/// Whether `derivation` extracts or renders images from a document.
fn images_from(derivation: &Derivation) -> bool {
    matches!(
        derivation.service,
        Service::EmbeddedImages | Service::PageRendering
    )
}

/// Run a file's worker rules, its source-text and linked-source rules, and every
/// route its other built-in rules need, and combine their reports.
///
/// # Errors
/// Returns an error only when the format has no routes at all, or a text
/// format's input cannot be decoded or parsed, and no worker, source-text, or
/// linked-source rule was selected. Malformed front matter is one failure of the
/// input. Every other failure is recorded against the affected rules.
pub async fn lint_file(
    mut request: FileRequest<'_>,
    services: HostServices<'_>,
    cancel: &Cancellation,
) -> Result<RunReport, String> {
    let attributed = match request.input {
        FileInput::Bytes(bytes) => services
            .provider
            .map(|provider| provider.clone().with_source(bytes)),
        FileInput::Capture(_) => None,
    };
    let services = HostServices {
        provider: attributed.as_ref().or(services.provider),
        ..services
    };
    let (format, input) = (request.format, request.input);
    let workers = request.workers.take();
    let gate = resolve_gate(&request, workers.as_ref(), services).await?;
    let runnable: Vec<_> = workers
        .iter()
        .flat_map(|workers| workers.rules)
        .filter(|rule| gate.admits(rule.id()))
        .cloned()
        .collect();
    let text = source_text::select(format, input, request.rules);
    let (linked, unlinked): (Vec<_>, Vec<_>) = request
        .rules
        .iter()
        .cloned()
        .partition(linked_source::select(format, request.rules));
    let linked = gate.admitted(&linked);
    let viewed: Vec<_> = unlinked
        .into_iter()
        .filter(|rule| text.is_none() || !source_text::reads(rule))
        .collect();
    let views_read = viewed.iter().any(|rule| gate.admits(rule.rule_id()));

    // The other stages run first, because a directive that hides only one of
    // their findings is still in use.
    let mut directives = OtherStage {
        failed: request
            .left_out
            .iter()
            .chain(gate.failed.iter().map(|(rule, _)| rule))
            .map(ToString::to_string)
            .collect(),
        ..OtherStage::default()
    };
    let mut others: Option<RunReport> = None;
    if let Some(file_sets) = request.file_sets {
        directives.extend(file_sets.directives.clone());
        others = (!file_sets.report.artifacts().is_empty()).then(|| file_sets.report.clone());
    }
    if let Some((source, rules)) = text {
        let rules = gate.admitted(&rules);
        if !rules.is_empty() {
            let comments_read = views_read || !runnable.is_empty();
            let stage =
                source_text::run(format, source, &rules, comments_read, services, cancel).await;
            directives.extend(stage.directives);
            others = Some(beside(others, stage.report));
        }
    }
    let mut native = None;
    if !linked.is_empty() {
        let slot = views_read.then_some(&mut native);
        let stage = linked_stage(&mut request, &linked, services, cancel, slot).await;
        directives.extend(stage.directives);
        others = Some(beside(others, stage.report));
    }
    if let Some(workers) = workers.filter(|_| !runnable.is_empty()) {
        let workers = WorkerInputs {
            rules: &runnable,
            ..workers
        };
        let views = if views_read {
            ViewDirectives::Checked
        } else {
            ViewDirectives::Unread
        };
        let stage = worker_stage(&request, workers, views, services, cancel).await;
        directives.extend(stage.directives);
        others = Some(beside(others, stage.report));
    }

    if others.is_some() && !document_read(format, &viewed, &gate) {
        others = others.map(|report| with_directive_mistakes(report, &request, services));
    }

    let unread_is_reported =
        !gate.unshown && (request.unread_is_reported || !gate.skipped.is_empty());
    let rules = share_directives(&viewed, directives);
    let views = if unread_is_reported && !views_read {
        // The other stages reported what they couldn't read.
        Ok(nothing_to_extract(&input, &[]))
    } else {
        let request = FileRequest {
            rules: &rules,
            ..request
        };
        lint_views(request, &gate, services, cancel, native).await
    };
    let report = match others {
        Some(others) => views
            .unwrap_or_else(|message| unreadable(input.bytes(), &gate.admitted(&rules), &message))
            .combine(others),
        None => views?,
    };
    Ok(record_types(report, &gate, format, input))
}

/// Add what the type gate decided, and report malformed front matter or MDX once.
fn record_types(
    report: RunReport,
    gate: &TypeGate,
    format: Format,
    input: FileInput<'_>,
) -> RunReport {
    let report = gate.record(report);
    let source = input
        .bytes()
        .and_then(|bytes| std::str::from_utf8(bytes).ok());
    let Some(source) = source else {
        return report;
    };
    let untyped = gate.failed.iter().map(|(_, reason)| reason.as_str());
    one_front_matter_failure(report, format, source, untyped)
}

async fn linked_stage(
    request: &mut FileRequest<'_>,
    rules: &[Rule],
    services: HostServices<'_>,
    cancel: &Cancellation,
    native: Option<&mut Option<omnicaliber_syntax::Extraction>>,
) -> StageResult {
    let offered = super::Services {
        provider: services.provider,
        urls: None,
        issues: services.issues,
        project: None,
    };
    let adapted = match (
        request.format,
        request
            .input
            .bytes()
            .and_then(|bytes| std::str::from_utf8(bytes).ok()),
    ) {
        (Format::Configured(id), Some(source))
            if id.comments && source.contains("omnicaliber-") =>
        {
            Some(source_text::comments(request.format, source, services, cancel).await)
        }
        _ => None,
    };
    let stage = linked_source::run(
        request.format,
        request.input.bytes(),
        rules,
        request.linked,
        linked_source::StageComments { adapted, native },
        Some(offered),
        cancel,
    )
    .await;
    if matches!(request.format, Format::Json | Format::Yaml)
        && let [artifact] = stage.report.artifacts()
    {
        request.unread_is_reported |= rules
            .iter()
            .all(|rule| artifact.empty_targets(rule.rule_id()).is_some());
    }
    stage
}

async fn worker_stage(
    request: &FileRequest<'_>,
    workers: WorkerInputs<'_>,
    views: ViewDirectives,
    services: HostServices<'_>,
    cancel: &Cancellation,
) -> StageResult {
    match (services.plugins, request.input) {
        (Some(plugins), FileInput::Bytes(bytes)) => {
            if let Some(d) = services.extractors.and_then(|e| e.diagnostics.as_ref()) {
                d.record(serde_json::json!({"kind":"route","format":request.format.name(),"view":"worker",
                    "steps":[],"rules":workers.rules.iter().map(|r|r.id().as_str()).collect::<Vec<_>>() }));
            }
            plugins
                .run_stage(request.format, bytes, workers, views, cancel)
                .await
        }
        (None, _) => StageResult::failed(workers.rules, "the host runs no plugins"),
        (_, FileInput::Capture(_)) => {
            StageResult::failed(workers.rules, "worker rules need file bytes")
        }
    }
}

/// Whether a rule reads the document's own view, which then reports the mistakes
/// in its suppression comments.
fn document_read(format: Format, rules: &[Rule], gate: &TypeGate) -> bool {
    admitted(format, rules, gate).is_ok_and(|planned| {
        planned.iter().any(|(route, rules)| {
            route.view == View::Document && route.derivations.is_empty() && !rules.is_empty()
        })
    })
}

/// Add the mistakes in a document's suppression comments. The document's view
/// reports them when it has rules, which know the IDs that a comment may name.
fn with_directive_mistakes(
    report: RunReport,
    request: &FileRequest<'_>,
    services: HostServices<'_>,
) -> RunReport {
    let FileInput::Bytes(bytes) = request.input else {
        return report;
    };
    let Ok(source) = std::str::from_utf8(bytes) else {
        return report;
    };
    let plugins = services.plugins.map(Host::known_rules);
    let known = crate::rule_definition::known_rules(request.rules).or(plugins.as_ref());
    match source_text::directive_mistakes(request.format, source, known) {
        Some(mistakes) => report.combine(mistakes),
        None => report,
    }
}

/// Add a stage's report to those of the stages before it.
fn beside(others: Option<RunReport>, report: RunReport) -> RunReport {
    match others {
        Some(others) => others.combine(report),
        None => report,
    }
}

/// Use the gate that the host computed, or decide the file's types now.
async fn resolve_gate(
    request: &FileRequest<'_>,
    workers: Option<&WorkerInputs<'_>>,
    services: HostServices<'_>,
) -> Result<TypeGate, String> {
    let Some(types) = request.types else {
        return Ok(TypeGate::default());
    };
    if let Some(gate) = types.gate {
        return Ok(gate.clone());
    }
    let rules = Selected {
        builtin: request.rules.to_vec(),
        workers: workers
            .map(|workers| workers.rules.to_vec())
            .unwrap_or_default(),
        file_sets: Vec::new(),
        left_out: Vec::new(),
        unread_is_reported: request.unread_is_reported,
    };
    type_gate(types, request.format, request.input, &rules, services).await
}

fn observe_routes(services: HostServices<'_>, format: Format, planned: &[(Route, Vec<Rule>)]) {
    if let Some(d) = services.extractors.and_then(|e| e.diagnostics.as_ref()) {
        for (route, rules) in planned {
            d.record(
                serde_json::json!({"kind":"route","format":format.name(),"view":route.view.name(),
                "steps":route.derivations.iter().map(|v|v.name).collect::<Vec<_>>(),
                "rules":rules.iter().map(|r|r.rule_id().as_str()).collect::<Vec<_>>() }),
            );
        }
    }
}

/// Run every route that the built-in rules need.
async fn lint_views(
    request: FileRequest<'_>,
    gate: &TypeGate,
    services: HostServices<'_>,
    cancel: &Cancellation,
    mut native: Option<omnicaliber_syntax::Extraction>,
) -> Result<RunReport, String> {
    let format = request.format;
    if format.is_text()
        && let FileInput::Bytes(bytes) = request.input
    {
        // Check first, because a file that no view decodes would look clean.
        std::str::from_utf8(bytes).map_err(|error| error.to_string())?;
    }
    if format.views().is_empty() && !format.is_text() && format.derivations().next().is_none() {
        return Err(format!(
            "{} input requires a configured extractor",
            format.name()
        ));
    }
    let planned = admitted(format, request.rules, gate)?;
    if planned.is_empty() {
        // No rule needs a derived view, or the format is TOML, which has none.
        return Ok(nothing_to_extract(
            &request.input,
            &gate.admitted(request.rules),
        ));
    }
    let mut run = RunReport::new(Vec::new(), false);
    observe_routes(services, format, &planned);
    let mut done = vec![false; planned.len()];
    for index in 0..planned.len() {
        if done[index] {
            continue;
        }
        let (route, rules) = &planned[index];
        // Routes that start from the same image derivation share one
        // extraction, so pixel and OCR rules see the same images.
        if let Some(first) = route.derivations.first().filter(|first| images_from(first)) {
            let members: Vec<_> = (index..planned.len())
                .filter(|&other| {
                    planned[other]
                        .0
                        .derivations
                        .first()
                        .is_some_and(|derivation| derivation.name == first.name)
                })
                .collect();
            for &member in &members {
                done[member] = true;
            }
            let group: Vec<_> = members
                .iter()
                .map(|&member| (&planned[member].0, planned[member].1.as_slice()))
                .collect();
            run = run.merge(images(first, &group, &request, services, cancel).await);
            continue;
        }
        done[index] = true;
        if needs_no_extraction(format, route, rules)
            || route.view == View::Comments && rules.is_empty()
        {
            run = run.merge(nothing_to_extract(&request.input, rules));
            continue;
        }
        let report = match services.blocked(route, format) {
            Some(reason) => Err(format!("{} unavailable: {reason}", route.describe(format))),
            None => run_route(route, &request, rules, services, cancel, &mut native)
                .await
                .map_err(|message| {
                    if route.derivations.is_empty() && route.view == View::Document {
                        message
                    } else {
                        format!("{}: {message}", route.describe(format))
                    }
                }),
        };
        let report = match report {
            Ok(mut report) => {
                if let Some(derivation) = route.derivations.first() {
                    report.record_derivations(&[derivation.name]);
                }
                report
            }
            // With no rule to fail, only the input itself can carry the error.
            Err(message)
                if rules.is_empty()
                    || (route.derivations.is_empty() && route.view == View::Document) =>
            {
                return Err(message);
            }
            Err(message) => failed_route(&request.input, rules, &message),
        };
        run = run.merge(report);
    }
    if let Some(extractors) = services.extractors {
        run.depend_on(&extractor_dependencies(&planned, extractors));
    }
    if let (Format::Configured(id), Some(plugins)) = (format, services.plugins) {
        let adapter = plugins.adapter_identity(id, cancel)?;
        run.depend_on(
            &request
                .rules
                .iter()
                .map(|rule| (rule.rule_id().clone(), adapter.clone()))
                .collect(),
        );
    }
    Ok(run)
}

/// The extractors behind each rule's routes. A rule can read several routes of
/// one file, so every artifact gets the same union.
fn extractor_dependencies(
    planned: &[(Route, Vec<Rule>)],
    extractors: &Extractors,
) -> BTreeMap<RuleId, serde_json::Value> {
    let mut dependencies: BTreeMap<RuleId, BTreeMap<&str, serde_json::Value>> = BTreeMap::new();
    let mut identities = BTreeMap::new();
    for (route, rules) in planned {
        for derivation in &route.derivations {
            let Some(extractor) = extractors.get(derivation.name) else {
                continue;
            };
            let identity = identities
                .entry(derivation.name)
                .or_insert_with(|| extractor.identity());
            for rule in rules {
                dependencies
                    .entry(rule.rule_id().clone())
                    .or_default()
                    .insert(derivation.name, identity.clone());
            }
        }
    }
    dependencies
        .into_iter()
        .map(|(rule, extractors)| (rule, serde_json::json!({"extractors": extractors})))
        .collect()
}

/// Whether only a model can decide the type that `rule` requires.
fn needs_model(plan: &crate::config::FacetPlan, rule: &Rule) -> bool {
    plan.requires()
        .get(rule.id())
        .and_then(|required| plan.namespaces().get(required.namespace()))
        .is_some_and(asks_model)
}

/// Split off the routes whose extractors this host lacks, and report their rules.
fn available<'a>(
    group: &[(&'a Route, &'a [Rule])],
    request: &FileRequest<'_>,
    services: HostServices<'_>,
) -> (Vec<(&'a Route, &'a [Rule])>, RunReport) {
    let mut failures = RunReport::new(Vec::new(), false);
    let mut runnable = Vec::new();
    for &(route, rules) in group {
        match route
            .derivations
            .iter()
            .find_map(|derivation| services.unavailable(derivation))
        {
            Some(reason) => {
                let message = format!("{} unavailable: {reason}", route.describe(request.format));
                failures = failures.merge(failed_route(&request.input, rules, &message));
            }
            None => runnable.push((route, rules)),
        }
    }
    (runnable, failures)
}

fn extract_images(
    extractors: &Extractors,
    first: &Derivation,
    bytes: &[u8],
    cancel: &Cancellation,
) -> Result<crate::image_extraction::Extraction, String> {
    extractors.images(first, cancel).and_then(|extractor| {
        let container = crate::extractors::container(first)?;
        let build = || extractor.extract(bytes, container);
        // Command adapters cache the validated response with its output limits.
        if extractors.views.is_some()
            && extractors
                .get(first.name)
                .is_some_and(|entry| entry.backend == crate::extractors::Backend::Command)
        {
            return build();
        }
        if let Some(cache) = &extractors.views
            && let Some(settings) = extractors
                .get(first.name)
                .and_then(|resolved| crate::view_cache::settings(first.name, resolved))
        {
            cache.reuse(first.name, bytes, &(settings, container), build, |result| {
                result.errors.is_empty()
            })
        } else {
            if let Some(d) = &extractors.diagnostics {
                d.view(
                    first.name,
                    if extractors.views.is_some() {
                        "unsupported"
                    } else {
                        "bypass"
                    },
                    bytes,
                    serde_json::Value::Null,
                );
            }
            build()
        }
    })
}

/// Extract images once for every route in `group`, which all start from
/// `first`, and run pixel rules on the images and prose rules on their OCR
/// text. A route whose own extractor is missing fails alone.
async fn images(
    first: &Derivation,
    group: &[(&Route, &[Rule])],
    request: &FileRequest<'_>,
    services: HostServices<'_>,
    cancel: &Cancellation,
) -> RunReport {
    let format = request.format;
    let (mut runnable, mut run) = available(group, request, services);
    if runnable.is_empty() {
        return run;
    }
    let fail = |run: RunReport, routes: &[(&Route, &[Rule])], message: &str| {
        routes.iter().fold(run, |run, (route, rules)| {
            run.merge(failed_route(
                &request.input,
                rules,
                &format!("{}: {message}", route.describe(format)),
            ))
        })
    };
    let FileInput::Bytes(bytes) = request.input else {
        return fail(run, &runnable, "needs file bytes");
    };
    let Some(extractors) = services.extractors else {
        return fail(run, &runnable, "the host runs no extractors");
    };
    // OCR starts only when an OCR route holds a rule that reads prose; the
    // suppression finalizer alone has nothing to recognize.
    let recognizer = runnable
        .iter()
        .filter(|(route, _)| route.view == View::MappedProse)
        .find(|(_, selected)| reads_prose(selected))
        .and_then(|(route, _)| route.derivations.last())
        .map(|derivation| derivation.name);
    let ocr = if let Some(derivation) = recognizer {
        match extractors.ocr(cancel) {
            Ok((backend, language)) => Some((backend, language, derivation)),
            Err(message) => {
                // Only the OCR routes fail; pixel rules still run.
                let (failed, kept): (Vec<_>, Vec<_>) = runnable
                    .into_iter()
                    .partition(|(route, _)| route.view == View::MappedProse);
                run = fail(run, &failed, &message);
                runnable = kept;
                None
            }
        }
    } else {
        None
    };
    let rules: Vec<Rule> = runnable
        .iter()
        .flat_map(|(_, selected)| selected.iter().cloned())
        .collect();
    if rules.is_empty() {
        return run;
    }
    let extraction = extract_images(extractors, first, bytes, cancel);
    let plan = request
        .types
        .map(|types| types.config.facet_plan(types.path))
        .transpose()
        .map(|plan| plan.map(|plan| plan.for_rules(&crate::rules::rule_ids(&rules))));
    let (extraction, plan) = match (extraction, plan) {
        (Ok(extraction), Ok(plan)) => (extraction, plan),
        (Err(message), _) | (_, Err(message)) => return fail(run, &runnable, &message),
    };
    let mut rules = rules;
    let mut classifier = None;
    // No signal describes an image inside a document, so the model decides.
    let asks = |rule: &Rule| plan.as_ref().is_some_and(|plan| needs_model(plan, rule));
    if !extraction.images.is_empty() && rules.iter().any(asks) {
        match services.classifier_client(Some(bytes)).await {
            Some(Ok(client)) => classifier = Some(client),
            Some(Err(reason)) => {
                let (failed, kept): (Vec<_>, Vec<_>) = rules.into_iter().partition(asks);
                let message = format!("classifying an image needs the model: {reason}");
                run = run.merge(failed_route(&request.input, &failed, &message));
                rules = kept;
                if rules.is_empty() {
                    return run;
                }
            }
            None => {}
        }
    }
    let mut report = super::lint_extracted_images(
        extraction,
        &rules,
        ocr.as_ref()
            .map(|(backend, language, derivation)| super::ImageOcr {
                backend: backend.as_ref() as &dyn OcrBackend,
                language: language.as_str(),
                derivation,
            }),
        plan.as_ref(),
        classifier.as_ref().or(services.provider),
    )
    .await;
    report.record_derivations(&[first.name]);
    run.merge(report)
}

fn document_view<'a>(
    source: &'a str,
    request: &FileRequest<'_>,
    rules: &[Rule],
    cache: Option<&crate::view_cache::ViewCache>,
) -> Result<InputDocument<'a>, String> {
    let fields = &request.selection.front_matter_fields;
    if let (Format::Html, Some(cache)) = (request.format, cache) {
        return crate::artifacts::html::Document::parse_with(source, |build| {
            cache.reuse(
                "html",
                source.as_bytes(),
                &"html",
                build,
                |(text, code, _)| text.unread().is_empty() && code.unread().is_empty(),
            )
        })
        .map(InputDocument::Html)
        .map_err(|e| e.to_string());
    }
    let mut document = parse_text(request.format, source, fields)?;
    if let (InputDocument::Markdown(doc), Some(cache)) = (&mut document, cache)
        && reads_prose(rules)
    {
        let Ok(view) = cache.reuse(
            "markdown",
            source.as_bytes(),
            &(request.format.name(), fields),
            || Ok::<_, std::convert::Infallible>(doc.prose()),
            |view| view.unread().is_empty(),
        );
        doc.set_prose(view);
    }
    Ok(document)
}

async fn run_route(
    route: &Route,
    request: &FileRequest<'_>,
    rules: &[Rule],
    services: HostServices<'_>,
    cancel: &Cancellation,
    native: &mut Option<omnicaliber_syntax::Extraction>,
) -> Result<RunReport, String> {
    let bytes = match (request.input, route.view) {
        (FileInput::Capture(document), View::WebsiteCapture) if route.derivations.is_empty() => {
            return Ok(InputDocument::Website(document)
                .lint(
                    rules,
                    run_services(services, None),
                    request.selection,
                    cancel,
                )
                .await);
        }
        (FileInput::Capture(_), _) => {
            return Err(format!(
                "{} needs file bytes",
                route.describe(request.format)
            ));
        }
        (FileInput::Bytes(bytes), _) => bytes,
    };
    if route.derivations.is_empty()
        && let Some(e) = services.extractors
        && let Some(d) = &e.diagnostics
    {
        let cached = route.view == View::Document
            && (request.format == Format::Html
                || request.format.input_kind() == crate::formats::InputKind::Markdown
                    && reads_prose(rules));
        if !cached || e.views.is_none() {
            d.view(
                if cached && request.format != Format::Html {
                    "markdown"
                } else if cached {
                    "html"
                } else {
                    route.view.name()
                },
                if cached { "bypass" } else { "unsupported" },
                bytes,
                serde_json::Value::Null,
            );
        }
    }
    match (route.derivations.as_slice(), route.view) {
        ([], View::Document) => {
            let source = std::str::from_utf8(bytes).map_err(|error| error.to_string())?;
            let cache = services
                .extractors
                .and_then(|extractors| extractors.views.as_ref());
            let document = document_view(source, request, rules, cache)?;
            Ok(lint_document(&document, request, rules, services, cancel).await)
        }
        ([], View::Comments | View::MappedProse) => {
            read_source(bytes, request, rules, services, cancel, native.take()).await
        }
        ([], View::PdfStructure) => {
            let document = super::prepare_pdf(bytes, rules)?;
            Ok(super::lint_pdf(&document, rules))
        }
        ([], View::Pixels) => {
            if rules.is_empty() {
                // Only a rule would decode the pixels.
                crate::ocr::validate_image(bytes)?;
            }
            Ok(super::lint_image(bytes.to_vec(), rules, None, services.provider).await)
        }
        ([derivation], view) => {
            derive(derivation, view, bytes, request, rules, services, cancel).await
        }
        _ => Err(format!(
            "{} is not supported",
            route.describe(request.format)
        )),
    }
}

/// Plain text, or text whose prose an adapter mapped to the original file. It
/// has no comments, so it holds no suppressions, and it offers no fixes.
struct AdaptedText<'a> {
    source: &'a str,
    index: SourceIndex,
    prose: ProseView,
}

impl TextSource for AdaptedText<'_> {
    fn source(&self) -> &str {
        self.source
    }
    fn resolve_evidence(&self, span: std::ops::Range<usize>) -> Result<evidence::Evidence, String> {
        self.index.evidence(self.source, span)
    }
}

impl ProseArtifact for AdaptedText<'_> {
    fn prose(&self) -> ProseView {
        self.prose.clone()
    }
    fn comments(&self) -> Vec<crate::artifacts::text::SourceComment> {
        Vec::new()
    }
}

/// Run the native view of plain text, source code, or a configured format.
async fn read_source(
    bytes: &[u8],
    request: &FileRequest<'_>,
    rules: &[Rule],
    services: HostServices<'_>,
    cancel: &Cancellation,
    native: Option<omnicaliber_syntax::Extraction>,
) -> Result<RunReport, String> {
    let source = std::str::from_utf8(bytes).map_err(|error| error.to_string())?;
    // Resolving references also checks documentation links, so leave the
    // inventory out when no rule asked for it.
    let references = request
        .project
        .filter(|_| {
            rules.iter().any(|rule| {
                matches!(
                    rule.executor(),
                    super::rule_executor::Executor::ProjectRelationships(_)
                )
            })
        })
        .and_then(|project| {
            let project = project.ok()?;
            let from = project.target?;
            Some(super::comments::CommentReferences {
                from,
                language: match request.format {
                    Format::Code(language) => Some(language),
                    // An adapter can replace the grammar for a known extension.
                    _ => super::comments::Language::from_path(&from.path),
                },
                index: project.index,
                documentation: None,
            })
        });
    let services_for_run = run_services(services, request.project.and_then(Result::err).map(Err));
    let view = match request.format {
        Format::Code(language) => {
            let extraction = native.unwrap_or_else(|| {
                omnicaliber_syntax::extract_comments(
                    source,
                    language,
                    omnicaliber_syntax::DEFAULT_CONTEXT_BYTES,
                )
            });
            return super::comments::lint_parsed(
                source,
                extraction,
                rules.to_vec(),
                services_for_run,
                references,
                cancel,
            )
            .await;
        }
        Format::Text => {
            AdaptedView::Prose(ProseView::plain_text(source).map_err(|error| error.to_string())?)
        }
        Format::Configured(id) => {
            let plugins = services.plugins.ok_or("the host runs no plugins")?;
            plugins.read_format(id, source, cancel).await?
        }
        format => return Err(format!("{} files need an extractor", format.name())),
    };
    let extraction = match view {
        AdaptedView::Prose(prose) => {
            let document = AdaptedText {
                source,
                index: SourceIndex::default(),
                prose,
            };
            return Ok(
                crate::semantic::lint_prose_async(&document, rules, services.provider).await,
            );
        }
        AdaptedView::Comments(extraction) => extraction,
    };
    super::comments::lint_rules(
        source,
        &extraction,
        rules.to_vec(),
        services_for_run,
        references,
        cancel,
    )
    .await
}

/// Run one derivation and the derived artifact's native view.
#[allow(
    clippy::too_many_arguments,
    reason = "the derivation, its input, and the run's services stay explicit"
)]
async fn derive(
    derivation: &Derivation,
    view: View,
    bytes: &[u8],
    request: &FileRequest<'_>,
    rules: &[Rule],
    services: HostServices<'_>,
    cancel: &Cancellation,
) -> Result<RunReport, String> {
    let extractors = services.extractors.ok_or("the host runs no extractors")?;
    if !matches!(derivation.service, Service::Ocr | Service::Transcription)
        && let Some(d) = &extractors.diagnostics
    {
        d.view(
            derivation.name,
            "unsupported",
            bytes,
            serde_json::Value::Null,
        );
    }
    match (derivation.service, view) {
        (Service::PdfText, View::MappedProse) => {
            let extracted = extractors.pdf_text(cancel, None)?.extract(bytes)?;
            let mut report = InputDocument::PdfText(&extracted.document)
                .lint(
                    rules,
                    run_services(services, None),
                    request.selection,
                    cancel,
                )
                .await;
            for message in extracted.errors {
                for rule in rules {
                    report.fail(Failure::rule(rule.rule_id().clone(), message.clone()));
                }
            }
            Ok(report)
        }
        (Service::DocumentText, View::MappedProse) => {
            let backend = extractors.docx_text(None)?;
            let extraction = tokio::select! {
                result = backend.extract(bytes) => result?,
                () = cancel.wait() => return Err("cancelled".into()),
            };
            if cancel.cancelled() {
                return Err("cancelled".into());
            }
            let mapped = extraction.mapped_text()?;
            let mut report =
                crate::semantic::lint_prose_async(&mapped, rules, services.provider).await;
            record_gaps(&mut report, derivation, rules, &extraction.gaps(&mapped));
            Ok(report)
        }
        (Service::Transcription, View::MappedProse) => {
            let (transcript, _) = extractors.transcribe(bytes, None, cancel)?;
            if cancel.cancelled() {
                return Err("cancelled".into());
            }
            let mut report =
                crate::semantic::lint_prose_async(&transcript, rules, services.provider).await;
            record_gaps(&mut report, derivation, rules, &transcript.gaps());
            Ok(report)
        }
        (Service::Ocr, View::MappedProse) => {
            let (backend, language) = extractors.ocr(cancel)?;
            Ok(super::lint_image(
                bytes.to_vec(),
                rules,
                Some((backend.as_ref() as &dyn OcrBackend, language.as_str())),
                services.provider,
            )
            .await)
        }
        (service, view) => Err(format!(
            "{} has no {} adapter for the {} view",
            derivation.name,
            service.name(),
            view.name()
        )),
    }
}

/// Report each extraction gap as an outcome of every rule on the route, so
/// none of them can claim the extracted text is clean.
fn record_gaps(
    report: &mut RunReport,
    derivation: &Derivation,
    rules: &[Rule],
    gaps: &[crate::extractors::Gap],
) {
    for gap in gaps {
        for rule in rules {
            report.record_outcome(TargetOutcome {
                rule: rule.rule_id().clone(),
                input: derivation.name.into(),
                target: gap.target.clone(),
                status: match gap.status {
                    crate::extractors::GapStatus::Failed => OutcomeStatus::Failed,
                    crate::extractors::GapStatus::Inconclusive => OutcomeStatus::Inconclusive,
                },
                reason: gap.reason.clone(),
            });
        }
    }
}

// Keep the answer the check used. A second lookup could read different target bytes.
struct ObservedResolver<'a> {
    resolver: DocumentResolver<'a>,
    answers: std::cell::RefCell<BTreeMap<String, LinkOutcome>>,
    lookups: Option<std::cell::RefCell<std::collections::BTreeSet<String>>>,
}

impl<'a> ObservedResolver<'a> {
    fn new(resolver: DocumentResolver<'a>, host: Option<&Host>) -> Self {
        Self {
            resolver,
            answers: std::cell::RefCell::default(),
            lookups: host
                .is_some_and(Host::inspecting_dependencies)
                .then(std::cell::RefCell::default),
        }
    }
}

impl ReferenceResolver for ObservedResolver<'_> {
    fn resolve(&self, reference: &ReferenceKind, from: &ArtifactRef) -> Resolution {
        let result = self
            .resolver
            .resolve_recording(reference, from, self.lookups.as_ref());
        if let ReferenceKind::File(destination) = reference {
            let outcome = match &result {
                Resolution::Missing(_) => LinkOutcome::Missing,
                Resolution::MissingFragment(_) => LinkOutcome::MissingFragment,
                Resolution::Resolved(target) => LinkOutcome::Verified(target.clone()),
                _ => LinkOutcome::Other,
            };
            self.answers
                .borrow_mut()
                .insert(destination.clone(), outcome);
        }
        result
    }
}

/// Run a text document with the project relationships its Markdown view yields.
async fn lint_document(
    document: &InputDocument<'_>,
    request: &FileRequest<'_>,
    rules: &[Rule],
    services: HostServices<'_>,
    cancel: &Cancellation,
) -> RunReport {
    let project = match (document, request.project) {
        (InputDocument::Markdown(markdown), Some(Ok(project))) => project.target.map(|from| {
            (
                project,
                from,
                ReferenceOverlay::new(markdown.source(), project.index.extract(markdown, from)),
                ObservedResolver::new(
                    project.index.within(from, markdown.source()),
                    services.plugins,
                ),
            )
        }),
        _ => None,
    };
    let relationships = project
        .as_ref()
        .map(
            |(project, from, references, resolver)| ProjectRelationships {
                from,
                references,
                resolver,
                supersession: project.supersession,
            },
        )
        .map(Ok)
        .or_else(|| request.project.and_then(Result::err).map(Err));
    let mut report = document
        .lint(
            rules,
            run_services(services, relationships),
            request.selection,
            cancel,
        )
        .await;
    let fields = &request.selection.front_matter_fields;
    if let InputDocument::Markdown(markdown) = document
        && !fields.is_empty()
    {
        use crate::rules::{Locality, catalog::Analysis};
        let selection = serde_json::json!({"front_matter_fields": fields});
        let body_start = markdown.front_matter().map_or(0, |data| data.span.end);
        for rule in rules {
            if matches!(
                rule.metadata().analysis(),
                Analysis::Prose | Analysis::EmailAddresses
            ) {
                let local = rule.metadata().locality() == Locality::Occurrence;
                report.select_prose_fields(rule.rule_id(), &selection, local.then_some(body_start));
            }
        }
    }
    if request.format == Format::Markdown
        && let Some((project, from, references, resolver)) = project
        && rules.iter().any(|r| {
            matches!(
                r.executor(),
                super::rule_executor::Executor::ProjectRelationships(_)
            )
        })
    {
        let answers = resolver.answers.into_inner();
        let occurrences: Vec<_> = references
            .occurrences()
            .iter()
            .filter_map(|reference| {
                let ReferenceKind::File(destination) = &reference.kind else {
                    return None;
                };
                Some(LinkCheck {
                    span: reference.span.clone(),
                    destination: destination.clone(),
                    image: reference.image,
                    outcome: answers
                        .get(destination)
                        .cloned()
                        .unwrap_or(LinkOutcome::Other),
                })
            })
            .collect();
        report.record_links(LinkChecks {
            lookups: resolver
                .lookups
                .map(std::cell::RefCell::into_inner)
                .unwrap_or_default(),
            configuration: project.configuration.to_owned(),
            from: from.clone(),
            snapshot: references.snapshot().digest().to_owned(),
            count: occurrences.len(),
            occurrences,
        });
    }
    report
}

fn run_services<'a>(
    services: HostServices<'a>,
    project: Option<Result<ProjectRelationships<'a>, &'a str>>,
) -> Services<'a> {
    Services {
        provider: services.provider,
        urls: services.urls,
        issues: services.issues,
        project,
    }
}

/// Whether any rule reads extracted prose. Extracted text has no comments,
/// so the suppression finalizer alone needs no extraction.
fn reads_prose(rules: &[Rule]) -> bool {
    rules.iter().any(|rule| {
        matches!(
            rule.executor(),
            super::rule_executor::Executor::Prose(_)
                | super::rule_executor::Executor::AsyncProse(_)
        )
    })
}

/// Complete a text route whose rules read no prose, without running its
/// extractor: there is no suppression in extracted text to report as unused.
fn nothing_to_extract(input: &FileInput<'_>, rules: &[Rule]) -> RunReport {
    let mut artifact = ArtifactAccumulator::new(
        "<input>".into(),
        "unevaluated",
        rules.iter().map(|rule| rule.rule_id().clone()).collect(),
    )
    .with_identities(super::evaluation_identities(rules));
    if let FileInput::Bytes(bytes) = input {
        artifact.capture_snapshot(Snapshot::new(bytes));
    }
    for rule in rules {
        artifact.record(rule.rule_id(), []);
    }
    RunReport::new(vec![artifact.finish()], false)
}

/// Record a route that could not run, failing each of its rules against the
/// original file snapshot.
fn failed_route(input: &FileInput<'_>, rules: &[Rule], message: &str) -> RunReport {
    RunReport::new(
        vec![failed_input(input.bytes(), rules, message).finish()],
        false,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::catalog::Analysis;

    fn describe(route: &Route, format: Format) -> String {
        route.describe(format)
    }

    fn described(format: Format, routes: &[Route]) -> Vec<String> {
        routes.iter().map(|route| describe(route, format)).collect()
    }

    #[test]
    fn default_routes_are_shortest_then_table_order() {
        for (format, analysis, expected) in [
            (
                Format::Pdf,
                Analysis::Prose,
                "pdf -[pdf-text]-> text: mapped-prose",
            ),
            (
                Format::Pdf,
                Analysis::ImagePixels,
                "pdf -[pdf-embedded-images]-> image: pixels",
            ),
            (
                Format::Docx,
                Analysis::Prose,
                "docx -[docx-text]-> text: mapped-prose",
            ),
            (Format::Markdown, Analysis::Prose, "markdown: document"),
        ] {
            assert_eq!(
                format
                    .route(analysis)
                    .map(|route| describe(&route, format))
                    .as_deref(),
                Some(expected)
            );
        }
    }

    #[test]
    fn accepted_derivations_select_every_route_built_from_them() {
        assert_eq!(
            described(
                Format::Pdf,
                &Format::Pdf.routes(Analysis::ImagePixels, &["pdf-rendered-pages"])
            ),
            ["pdf -[pdf-rendered-pages]-> image: pixels"]
        );
        assert_eq!(
            described(
                Format::Pdf,
                &Format::Pdf.routes(
                    Analysis::ImagePixels,
                    &["pdf-embedded-images", "pdf-rendered-pages"]
                )
            ),
            [
                "pdf -[pdf-embedded-images]-> image: pixels",
                "pdf -[pdf-rendered-pages]-> image: pixels"
            ]
        );
        // A native view needs no derivation, so a restriction never hides it.
        assert_eq!(
            described(
                Format::Image,
                &Format::Image.routes(Analysis::ImagePixels, &["pdf-rendered-pages"])
            ),
            ["image: pixels"]
        );
    }

    #[test]
    fn a_rule_joins_each_route_its_derivations_allow() -> Result<(), String> {
        let rule = crate::rules::unused_suppression()?.with_derivations(vec![
            "pdf-text",
            "pdf-rendered-pages",
            "image-ocr",
        ]);
        let planned = plan(Format::Pdf, &[rule])?;
        let routes: Vec<_> = planned.iter().map(|(route, _)| route.clone()).collect();
        assert_eq!(
            described(Format::Pdf, &routes),
            [
                "pdf -[pdf-text]-> text: mapped-prose",
                "pdf -[pdf-rendered-pages]-> image -[image-ocr]-> text: mapped-prose"
            ]
        );
        Ok(())
    }

    #[test]
    fn derivations_from_other_formats_leave_the_default_route() -> Result<(), String> {
        let pdf_only = crate::rules::unused_suppression()?.with_derivations(vec!["pdf-text"]);
        let planned = plan(Format::Image, &[pdf_only])?;
        let routes: Vec<_> = planned.iter().map(|(route, _)| route.clone()).collect();
        assert_eq!(
            described(Format::Image, &routes),
            ["image -[image-ocr]-> text: mapped-prose"]
        );
        let image_only = crate::rules::unused_suppression()?.with_derivations(vec!["image-ocr"]);
        let planned = plan(Format::Pdf, &[image_only])?;
        let routes: Vec<_> = planned.iter().map(|(route, _)| route.clone()).collect();
        assert_eq!(
            described(Format::Pdf, &routes),
            ["pdf -[pdf-text]-> text: mapped-prose"]
        );
        Ok(())
    }

    #[test]
    fn unrunnable_routes_are_rejected_by_name() -> Result<(), String> {
        // OCR over extracted images is a supported chain.
        let chained = crate::rules::unused_suppression()?
            .with_derivations(vec!["docx-embedded-images", "image-ocr"]);
        validate(Format::Docx, &[chained], false)?;
        validate(Format::Docx, &[crate::rules::unused_suppression()?], false)?;
        validate(Format::Audio, &[crate::rules::unused_suppression()?], false)?;
        // Every registered derivation has an adapter, so only a route the
        // router never builds, such as text read as pixels, is unadapted.
        let text = *crate::formats::derivation("pdf-text").ok_or("pdf-text")?;
        let unrunnable = Route {
            derivations: vec![text],
            view: View::Pixels,
        };
        assert_eq!(unadapted(&unrunnable), Some("pdf-text"));
        let unreachable =
            crate::rules::unused_suppression()?.with_derivations(vec!["docx-embedded-images"]);
        let error = validate(Format::Docx, &[unreachable], false)
            .err()
            .unwrap_or_default();
        assert!(error.contains("through [docx-embedded-images]"), "{error}");
        Ok(())
    }

    #[test]
    fn media_types_recognize_formats() {
        assert_eq!(
            Format::from_media_type("application/pdf; charset=binary"),
            Some(Format::Pdf)
        );
        assert_eq!(Format::from_media_type("IMAGE/JPEG"), Some(Format::Image));
        assert_eq!(Format::from_media_type("application/x-unknown"), None);
    }

    #[test]
    fn only_text_formats_parse_a_document() {
        for format in Format::all().filter(|format| !format.is_text()) {
            assert!(
                parse_text(format, "", &std::collections::BTreeSet::new()).is_err(),
                "{}",
                format.name()
            );
        }
    }
}
