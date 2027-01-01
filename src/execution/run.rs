//! One run over several inputs, as a plan and a run (ADR 0065).
//!
//! [`RunPlan`] decides which rules check each input and which file-set rules the
//! run needs. It reads no checked content and starts no program. The host then
//! connects the models that the plan's rules need, and [`Run`] checks the inputs
//! in one fixed order: file-set rules, each input, then the files that only a
//! file-set rule reported. A run that fixes changes every file before that.
mod fixing;
pub mod git_plan;
pub mod linked_files;
pub mod read_log;
pub mod reference_inputs;
pub mod skips;
pub mod website_inputs;

use std::{
    collections::BTreeMap,
    io::Read as _,
    path::{MAIN_SEPARATOR, Path, PathBuf},
    sync::Arc,
};

use futures_util::{StreamExt, stream};

use super::{
    file_sets::{DueFileSets, FileSetOptions, FileSetResult, FileSetRun},
    file_type::{DeferredModel, FileTypes, TypeGate, type_gate},
    model_calls::ModelService,
    run_input::RunInput,
    run_results::{Failure, FailureSubject, RunReport},
    target_rules::TargetRules,
    views::{self, FileInput, FileRequest, HostServices},
    worker_stage::WorkerInputs,
};
use crate::{
    accounting::Account,
    cancellation::Cancellation,
    config::Selected,
    decisions::OpenRouter,
    describe::FileDescription,
    extractors::ConfiguredPrograms,
    finding_management::baseline::Baseline,
    formats::Format,
    issue_state::IssueStates,
    plugins::{Host, Requested, own_path, read_stable},
    rule_services::{RuleService, RuleServices},
    rules::{Rule, catalog::Analysis},
    texts::Texts,
    url_fetch::UrlRetrieval,
};
use fixing::Fixes;
pub use fixing::{FixHost, FixedFile};
use git_plan::GitBaseline;
use linked_files::Checkout;
use read_log::ReadLog;
use reference_inputs::ReferenceInputs;
use skips::Applicability;

/// An input and the rules that can check it.
#[derive(Clone)]
pub struct SelectedInput {
    format: Result<Format, String>,
    /// The input.
    pub input: RunInput,
    /// The rules that check it. Empty for an input that no format reads, whose
    /// check then fails with the reason, and for one that the plan rejected.
    pub rules: Selected,
    /// Why the run fails this input without checking it.
    pub rejected: Option<String>,
    /// Search-only inputs keep their own format and never enter a fix pass.
    incoming: bool,
    /// The immutable referrer snapshot or text supplied by the fix pass.
    fixed: Option<Arc<[u8]>>,
}

/// What a plan does with an input that it can't select rules for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reject {
    /// Fail the plan, so that nothing runs.
    Plan,
    /// Skip disabled or unconfigured rules per input. All other selection errors fail the plan.
    SkipDisabled,
    /// Allow policy assertions to inspect skipped rules even when none can run.
    PolicyCase,
    /// Fail the input and run the others. This also rejects an input that has no
    /// text to edit, for a host that proposes fixes.
    Input,
}

/// Files that a caller named, which are never globs.
#[must_use]
pub fn named(inputs: &[RunInput]) -> Vec<Requested> {
    let paths = inputs.iter().filter_map(RunInput::path);
    paths.map(|path| Requested::File(path.into())).collect()
}

/// The report's name for a file that no input names: relative to `base`, or
/// absolute outside it.
#[must_use]
pub fn display_name(base: &Path, path: &Path) -> String {
    let resolved = || {
        let base = base.canonicalize().ok()?;
        own_path(path)
            .strip_prefix(base)
            .ok()
            .map(Path::to_path_buf)
    };
    path.strip_prefix(base)
        .ok()
        .map(Path::to_path_buf)
        .or_else(resolved)
        .map_or_else(
            || path.display().to_string(),
            |path| path.display().to_string().replace(MAIN_SEPARATOR, "/"),
        )
}

/// What a host asks a plan to select.
pub struct PlanRequest<'a> {
    /// The inputs to check, after any filtering.
    pub inputs: Vec<RunInput>,
    /// What the caller asked for before any filtering, which decides the file-set
    /// rules that the run needs. A directory can reach one that has no input. `None` is
    /// for a host that runs no file-set rule, which are then left out and recorded.
    pub arguments: Option<&'a [Requested]>,
    /// The rules that the caller named, or none for every enabled rule.
    pub selected: &'a [String],
    /// The services that the host can supply. A rule that needs another one is left
    /// out and recorded.
    pub offered: RuleServices,
    /// Whether the host shows which rules it skipped. If it doesn't, malformed input
    /// fails even when every rule that could read it was skipped.
    pub shows_skips: bool,
    /// What an invalid input fails.
    pub reject: Reject,
}

/// Selection and failures from a search for incoming links.
pub struct Incoming {
    /// Rule that requested this search.
    pub rule: crate::rule_id::RuleId,
    /// Referring files and the snapshots that supplied the offsets.
    pub sources: Vec<(RunInput, Vec<u8>)>,
    /// Selected directive offsets by checkout-relative path.
    pub offsets: std::collections::HashMap<String, Vec<usize>>,
    /// Failed searches, kept alongside successful checks.
    pub errors: Vec<(String, String)>,
}

impl Incoming {
    /// Start a search without assuming that the host will find a link.
    #[must_use]
    pub fn new(rule: crate::rule_id::RuleId) -> Self {
        Self {
            rule,
            sources: Vec::new(),
            offsets: std::collections::HashMap::new(),
            errors: Vec::new(),
        }
    }
}

/// What a run will check: each input's rules, the file-set rules, and the rules
/// left out with the reason.
pub struct RunPlan {
    incoming: Option<Incoming>,
    host: Host,
    inputs: Vec<SelectedInput>,
    /// The inputs that only file-set rules can read, by their place among all inputs.
    members: BTreeMap<usize, RunInput>,
    due: Box<DueFileSets>,
    skips: Applicability,
    /// The rules that the caller named.
    selected: Vec<String>,
    shows_skips: bool,
}

impl RunPlan {
    /// Include only the requested rule on each additional source snapshot.
    ///
    /// # Errors
    /// The source policy cannot select that rule.
    pub fn with_incoming(
        host: Host,
        request: PlanRequest<'_>,
        mut search: Incoming,
    ) -> Result<Self, String> {
        let mut plan = Self::plan(
            host,
            request,
            &[],
            (!search.sources.is_empty()).then_some(search.rule.as_str()),
        )?;
        for (input, bytes) in std::mem::take(&mut search.sources) {
            let rules = plan
                .host
                .configuration()
                .select(input.path(), &[search.rule.to_string()])?;
            plan.inputs.push(SelectedInput {
                format: plan.host.configuration().format(None, input.path()),
                input,
                rules,
                rejected: None,
                incoming: true,
                fixed: Some(bytes.into()),
            });
        }
        plan.incoming = Some(search);
        Ok(plan)
    }

    /// Whether to repeat discovery even when it found no referrers.
    #[must_use]
    pub const fn searches_links(&self) -> bool {
        self.incoming.is_some()
    }

    /// Select the rules for each input. One that only file-set rules can read is
    /// left to them.
    ///
    /// # Errors
    /// Rejects an invalid selection as the request says, a named rule that can check none of the
    /// inputs, and a format that the caller named for the run but that nothing
    /// defines.
    pub fn new(host: Host, request: PlanRequest<'_>) -> Result<Self, String> {
        Self::plan(host, request, &[], None)
    }

    /// Describe literal paths as if the missing files had been created.
    /// Only return the projection so the caller cannot execute a hypothetical plan.
    ///
    /// # Errors
    /// Rejects invalid plans and inputs that no format or file set can read.
    pub fn describe_paths(
        host: Host,
        request: PlanRequest<'_>,
    ) -> Result<(Vec<FileDescription>, Applicability), String> {
        let proposed = Self::missing_paths(&request);
        let mut plan = Self::plan(host, request, &proposed, None)?;
        Ok((plan.describe()?, plan.skips))
    }

    /// Include new fixture files when discovering the members of a comparison.
    ///
    /// # Errors
    /// Rejects invalid plans and missing fixture contents.
    pub fn for_fixture(
        host: Host,
        request: PlanRequest<'_>,
        texts: &Texts,
    ) -> Result<Self, String> {
        let proposed = Self::missing_paths(&request);
        for input in &request.inputs {
            if input.path().and_then(|path| texts.get(path)).is_none() {
                return Err(format!("{}: missing fixture text", input.display()));
            }
        }
        Self::plan(host.with_texts(texts.clone()), request, &proposed, None)
    }

    fn missing_paths(request: &PlanRequest<'_>) -> Vec<PathBuf> {
        request
            .inputs
            .iter()
            .filter_map(RunInput::path)
            .filter(|path| {
                path.symlink_metadata()
                    .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound)
            })
            .map(own_path)
            .collect()
    }

    fn plan(
        host: Host,
        request: PlanRequest<'_>,
        proposed: &[PathBuf],
        incoming: Option<&str>,
    ) -> Result<Self, String> {
        let due = request
            .arguments
            .map(|arguments| {
                host.due_with_proposed(
                    arguments,
                    request.selected,
                    proposed,
                    request.reject == Reject::PolicyCase,
                )
            })
            .transpose()?
            .unwrap_or_default();
        Self::plan_with_sets(host, request, due, incoming)
    }

    pub(super) fn plan_with_sets(
        host: Host,
        request: PlanRequest<'_>,
        due: DueFileSets,
        incoming: Option<&str>,
    ) -> Result<Self, String> {
        let PlanRequest {
            inputs,
            arguments,
            selected,
            offered,
            shows_skips,
            reject,
        } = request;
        let mut skips = Applicability::for_run(&due);
        let mut planned = Vec::new();
        let mut members = BTreeMap::new();
        let only_enabled = matches!(reject, Reject::SkipDisabled | Reject::PolicyCase);
        if only_enabled {
            host.configuration()
                .check_selected_ids(selected, reject == Reject::PolicyCase)?;
        }
        let mut select = host.configuration().plan_selections(selected, only_enabled);
        let checkout = host.planning_checkout(&inputs);
        for (place, input) in inputs.into_iter().enumerate() {
            let target = if reject == Reject::Input && !is_editable(&host, &input) {
                Err(NOT_EDITABLE.into())
            } else {
                host.plan_target(&input, &checkout, &mut select, &due.rules, &due.skipped)
            };
            let target = match target {
                Ok(target) => target,
                Err(error) if reject == Reject::Input => {
                    planned.push(SelectedInput {
                        format: Err(error.clone()),
                        input,
                        rules: Selected::default(),
                        rejected: Some(error),
                        incoming: false,
                        fixed: None,
                    });
                    continue;
                }
                Err(error) => return Err(format!("{}: {error}", input.display())),
            };
            // The named format applies to every input, so none of them can be read.
            if let (TargetRules::Unreadable(error, _), Some(_)) = (&target, &host.named_format) {
                return Err(format!("{}: {error}", input.display()));
            }
            let (format, rules) = match target {
                TargetRules::Check(rules) => (Ok(rules.format), skips.keep(&input, rules)),
                TargetRules::MemberOnly => {
                    members.insert(place, input);
                    continue;
                }
                TargetRules::Unreadable(error, ids) => (Err(error), skips.unreadable(&input, ids)),
            };
            planned.push(SelectedInput {
                format,
                input,
                rules,
                rejected: None,
                incoming: false,
                fixed: None,
            });
        }
        drop(select);
        // A member without a document format never recorded a per-file skip.
        if reject != Reject::Input
            && planned.is_empty()
            && let Some(id) = selected.iter().find(|id| {
                Some(id.as_str()) != incoming
                    && !due.rules.iter().any(|rule| rule.id().as_str() == *id)
            })
        {
            return Err(format!("{id} can't check any input"));
        }
        if let Some(incoming) = incoming {
            let ordinary: Vec<_> = selected
                .iter()
                .filter(|id| *id != incoming)
                .cloned()
                .collect();
            skips.require(&ordinary)?;
        } else if reject != Reject::PolicyCase {
            skips.require(selected)?;
        }
        for selected in &mut planned {
            skips.leave_unoffered(&host, selected, offered, arguments.is_some())?;
            selected.rules.unread_is_reported &= shows_skips;
        }
        Ok(Self {
            host,
            incoming: None,
            inputs: planned,
            members,
            due: Box::new(due),
            skips,
            selected: selected.to_vec(),
            shows_skips,
        })
    }

    /// Describe the rules that would run on each input, and their facets, in input
    /// order. A file-set rule counts only for an input that would make it run as the
    /// only argument. For another that a format
    /// reads, [`Self::skips`] then has a note.
    ///
    /// # Errors
    /// Names an input that no format reads, or that the plan rejected.
    pub fn describe(&mut self) -> Result<Vec<FileDescription>, String> {
        let described = self.describe_inputs()?;
        for SelectedInput {
            input,
            rules,
            format,
            ..
        } in &self.inputs
        {
            let only = named(std::slice::from_ref(input));
            for rule in &self.due.rules {
                if rules.file_sets.iter().any(|on| on.id() == rule.id()) && !rule.due(&only) {
                    let format = format.clone()?;
                    self.skips.note_no_members(input, format, rule.id());
                }
            }
        }
        Ok(described)
    }

    fn describe_inputs(&self) -> Result<Vec<FileDescription>, String> {
        let mut inputs = self.inputs.iter();
        (0..self.inputs.len() + self.members.len())
            .filter_map(|place| match self.members.get(&place) {
                Some(member) => Some((member, None)),
                None => inputs.next().map(|planned| (&planned.input, Some(planned))),
            })
            .map(|(input, planned)| {
                self.describe_input(input, planned)
                    .map_err(|error| format!("{}: {error}", input.display()))
            })
            .collect()
    }

    fn describe_input(
        &self,
        input: &RunInput,
        planned: Option<&SelectedInput>,
    ) -> Result<FileDescription, String> {
        let config = self.host.configuration();
        let path = input.path();
        let mut rules = if let Some(SelectedInput {
            rules,
            rejected,
            format,
            ..
        }) = planned
        {
            if let Some(reason) = rejected {
                return Err(reason.clone());
            }
            format.clone()?;
            rules.clone()
        } else {
            Selected {
                file_sets: config.select(path, &self.selected)?.file_sets,
                ..Selected::default()
            }
        };
        let only = named(std::slice::from_ref(input));
        rules.file_sets.retain(|rule| {
            let mut due = self.due.rules.iter();
            due.any(|known| known.id() == rule.id() && known.due(&only))
        });
        let ids = rules.ids();
        // An empty selection means every rule, so it can't stand for none.
        let (rules, facets) = if ids.is_empty() {
            (Vec::new(), Vec::new())
        } else {
            (
                self.host.describe(path, &ids)?,
                config.describe_facets(path, &ids)?,
            )
        };
        Ok(FileDescription {
            path: Some(input.display().into()),
            rules,
            facets,
        })
    }

    /// The plugin host that selected the rules.
    #[must_use]
    pub const fn host(&self) -> &Host {
        &self.host
    }

    /// The inputs that the run checks itself, each with its rules.
    #[must_use]
    pub fn inputs(&self) -> &[SelectedInput] {
        &self.inputs
    }

    pub(super) fn explain_unrecognized_inputs(&mut self, message: &str) {
        for selected in &mut self.inputs {
            if let Err(error) = &mut selected.format
                && selected.rejected.is_none()
                && selected
                    .input
                    .path()
                    .is_some_and(|path| self.host.unrecognized(path))
            {
                message.clone_into(error);
            }
        }
    }

    /// The file-set rules that the run needs.
    #[must_use]
    pub const fn file_sets(&self) -> &DueFileSets {
        &self.due
    }

    /// The rules that can't check an input, with the reason.
    #[must_use]
    pub const fn skips(&self) -> &Applicability {
        &self.skips
    }

    /// The rules of each input that the run checks itself.
    pub fn selections(&self) -> impl Iterator<Item = &Selected> {
        self.inputs.iter().map(|selected| &selected.rules)
    }
}

/// Network services that rules use.
#[derive(Clone)]
pub struct Network {
    /// URL retrieval and its managed cache.
    pub urls: Arc<UrlRetrieval>,
    /// GitHub issue-state lookups and their managed cache (ADR 0054).
    pub issues: Arc<IssueStates>,
}

/// The services that a host connected for a run.
#[derive(Default)]
pub struct RunServices {
    /// Serves built-in rules that call the decision model, and classifies files.
    pub provider: Option<OpenRouter>,
    /// Classifies files when no rule needs `provider`. It connects only when a
    /// file's signals leave its type open.
    pub classifier: Option<DeferredModel>,
    /// Serves worker rules that call models.
    pub workers: Option<ModelService>,
    /// Absent where the host performs no network access.
    pub network: Option<Network>,
}

/// The files that an estimate counts as checked before.
pub struct Reuse {
    /// The commit to compare files with.
    pub baseline: GitBaseline,
    /// The run's account. Requests for unchanged files are counted apart.
    pub account: Account,
}

/// How a run reads its files and reports on them, and when it stops. A host sets
/// every field, so that none can be forgotten.
pub struct RunSettings {
    /// The directory that linked files resolve from, and that names the files
    /// that only a file-set rule reports.
    pub base: PathBuf,
    /// The project inputs file, when the host reads one.
    pub project_inputs: Option<PathBuf>,
    /// The revision that linked files are compared with, when the caller named one.
    pub linked_base: Option<String>,
    /// The format that the user named for every Markdown and MDX file of the run, so for
    /// linked ones too. A format named for one input isn't this.
    pub linked_format: Option<String>,
    /// Read instead of the files on disk, for inputs and for every file that core
    /// reads for a rule. A path here needs no file.
    pub texts: Texts,
    /// Receives the project and linked files that the run looks up.
    pub reads: ReadLog,
    /// Estimate model costs. Workers can run during an estimate. This does not stop
    /// built-in rules from using the network, so the plan must offer only the
    /// services that the host can price.
    pub planning: bool,
    /// The files to count as checked before, for an estimate.
    pub reuse: Option<Reuse>,
    /// Findings that were accepted before.
    pub baseline: Option<Baseline>,
    /// Stops the run, such as when a client cancels its request.
    pub cancel: Cancellation,
}

/// A planned run with its services. It can only check or fix, once.
pub struct Run {
    discovery: Option<Incoming>,
    host: Arc<Host>,
    inputs: Vec<SelectedInput>,
    due: Box<DueFileSets>,
    skips: Applicability,
    shows_skips: bool,
    models: Models,
    /// The commit to compare files with, and the models for unchanged files.
    reuse: Option<(GitBaseline, Models)>,
    network: Option<Network>,
    /// The project inputs file, to read the projects again after fixing.
    project_inputs: Option<PathBuf>,
    /// Or why a run that fixed its files couldn't read them again.
    references: Option<Result<ReferenceInputs, String>>,
    checkout: Box<Checkout>,
    texts: Texts,
    reads: ReadLog,
    base: PathBuf,
    planning: bool,
    baseline: Option<Baseline>,
    cancel: Cancellation,
}

/// The models that the checks of files share.
#[derive(Clone, Default)]
struct Models {
    /// Serves rules, and classifies files.
    provider: Option<OpenRouter>,
    /// Only classifies files.
    classifier: Option<DeferredModel>,
}

impl Models {
    /// Change each client, or say why it can't serve the run.
    fn map(
        self,
        change: impl Fn(OpenRouter) -> Result<OpenRouter, String> + Clone + Send + Sync + 'static,
    ) -> Result<Self, String> {
        Ok(Self {
            provider: self.provider.map(&change).transpose()?,
            classifier: self.classifier.map(|classifier| {
                DeferredModel::new(move || {
                    let (classifier, change) = (classifier.clone(), change.clone());
                    Box::pin(async move { change(classifier.client().await?) })
                })
            }),
        })
    }

    fn for_file(&self, input: &RunInput) -> Self {
        let artifact = input.display();
        let Self {
            provider,
            classifier,
        } = self.clone();
        Self {
            provider: provider.map(|provider| provider.with_artifact(artifact)),
            classifier: classifier.map(|classifier| classifier.with_artifact(artifact)),
        }
    }
}

/// What a run found, and the rules that it left out.
pub struct RunOutcome {
    /// Each input's results, then those of the files that only a file-set rule
    /// reported, then the file-set rules' records.
    pub report: RunReport,
    /// The rules that couldn't check an input, with the reason.
    pub skips: Applicability,
    /// The plugin host, which can render the report.
    pub host: Arc<Host>,
}

impl Run {
    /// Prepare `plan` with the services that its rules need, and read the project
    /// inputs.
    ///
    /// # Errors
    /// Rejects a plan that needs a service that `services` lacks, and project
    /// inputs that can't be read.
    pub fn new(
        plan: RunPlan,
        services: RunServices,
        settings: RunSettings,
    ) -> Result<Self, String> {
        let RunPlan {
            mut host,
            incoming,
            inputs,
            due,
            skips,
            shows_skips,
            ..
        } = plan;
        let RunServices {
            provider,
            classifier,
            workers,
            network,
        } = services;
        let RunSettings {
            base,
            project_inputs,
            linked_base,
            linked_format,
            texts,
            reads,
            planning,
            reuse,
            baseline,
            cancel,
        } = settings;
        require_models(
            &host,
            &inputs,
            provider.is_some(),
            workers.is_some() || planning,
        )?;
        if let Some(workers) = workers {
            host = host.with_models(workers);
        }
        host = host.with_texts(texts.clone());
        let references = project_inputs
            .as_deref()
            .map(|path| ReferenceInputs::read(path, host.configuration(), &reads, &texts))
            .transpose()?;
        let stop = cancel.clone();
        let models = Models {
            provider,
            classifier,
        }
        .map(move |client| Ok(client.with_cancellation(stop.clone())))?;
        let reuse = reuse
            .map(|Reuse { baseline, account }| {
                let account = account.with_reuse_candidate()?;
                let models = models
                    .clone()
                    .map(move |client| client.with_account(account.clone()))?;
                Ok::<_, String>((baseline, models))
            })
            .transpose()?;
        let mut checkout = Checkout::new(base.clone())
            .with_base(linked_base)
            .with_format(linked_format.as_deref())
            .with_texts(texts.clone())
            .with_log(reads.clone());
        let discovery = incoming.map(|mut search| {
            checkout.incoming = std::mem::take(&mut search.offsets);
            search
        });
        Ok(Self {
            discovery,
            models,
            reuse,
            checkout: Box::new(checkout),
            planning,
            baseline,
            host: Arc::new(host),
            inputs,
            due,
            skips,
            shows_skips,
            network,
            project_inputs,
            references: references.map(Ok),
            texts,
            reads,
            base,
            cancel,
        })
    }

    /// Run the file-set rules, then check each input. Up to the host's job limit,
    /// files run at once, each on its own blocking thread, so a panic fails only
    /// its file. `on_file` receives each input's report in input order, as soon
    /// as it and those before it finish. A pending selector minimum delays
    /// that file and later files until selection finishes. Files reported only
    /// by file-set rules follow, then the file-set records without an input.
    /// The callback may add failures, such as a rendering error.
    ///
    /// # Errors
    /// Reports a file-set rule that the host can't look up, and an error from
    /// `on_file`, which ends the run. Other failures are in the report.
    pub async fn check(
        self,
        on_file: impl FnMut(Option<&RunInput>, &mut RunReport) -> Result<(), String>,
    ) -> Result<RunOutcome, String> {
        self.report(Fixes::default(), on_file).await
    }

    async fn bind_references(&mut self) -> Vec<serde_json::Value> {
        let mut references = super::reference_view::Collection::default();
        for input in &mut self.inputs {
            references
                .bind(
                    &self.host,
                    &mut input.rules.builtin,
                    &self.reads,
                    &self.cancel,
                )
                .await;
        }
        references.evidence
    }

    /// The steps of [`Self::check`]. `fixes` is empty unless the run fixed its files
    /// first.
    async fn report(
        mut self,
        fixes: Fixes,
        mut on_file: impl FnMut(Option<&RunInput>, &mut RunReport) -> Result<(), String>,
    ) -> Result<RunOutcome, String> {
        let evidence = Box::pin(self.bind_references()).await;
        let skips = std::mem::take(&mut self.skips);
        let host = Arc::clone(&self.host);
        let runtime = tokio::runtime::Handle::current();
        let run = Arc::new(self);
        // Reading and parsing the members would keep the caller from noticing an
        // interrupt.
        let file_sets = {
            let (run, runtime) = (Arc::clone(&run), runtime.clone());
            tokio::task::spawn_blocking(move || runtime.block_on(run.run_file_sets()))
                .await
                .map_err(|error| format!("file-set rules failed: {error}"))??
        };
        let file_sets = Arc::new(file_sets);
        let mut checks = stream::iter(0..run.inputs.len())
            .map(|index| {
                let (run, runtime) = (Arc::clone(&run), runtime.clone());
                let file_sets = Arc::clone(&file_sets);
                async move {
                    let input = run.inputs[index].input.clone();
                    let report = tokio::task::spawn_blocking(move || {
                        let file_sets = file_sets.as_ref().as_ref();
                        runtime.block_on(run.check_input(&run.inputs[index], file_sets))
                    })
                    .await
                    .unwrap_or_else(|error| failed(&input, stopped(error)));
                    (input, report)
                }
            })
            .buffered(host.jobs.max(1));
        // An estimate of no files is still an estimate.
        let mut reports = vec![RunReport::new(Vec::new(), run.planning)];
        if let Some(search) = &run.discovery {
            let errors = &search.errors;
            reports[0].set_details(serde_json::json!({"sync_discovery":{"complete":errors.is_empty(),"errors":errors}}));
            for (path, message) in errors {
                let mut failure = RunReport::not_run(path, [search.rule.clone()], message);
                on_file(None, &mut failure)?;
                reports.push(failure);
            }
        }
        if !evidence.is_empty() {
            let mut details = reports[0].details().cloned().unwrap_or_default();
            details["reference_views"] = serde_json::Value::Array(evidence);
            reports[0].set_details(details);
        }
        let mut groups = super::run_results::ReportedGroups::default();
        let mut deferred = Vec::new();
        let mut unfixed = fixes.unfixed.into_iter();
        while let Some((input, mut report)) = checks.next().await {
            if let Some(reason) = unfixed.next().flatten() {
                fail_fix(&mut report, reason);
            }
            if deferred.is_empty() && !report.pending_selector_requirement() {
                groups.retain_first(&mut report);
                on_file(Some(&input), &mut report)?;
            } else {
                deferred.push(input);
            }
            reports.push(report);
        }
        if !deferred.is_empty() {
            RunReport::enforce_selector_requirements(&mut reports);
            let start = reports.len() - deferred.len();
            for (input, report) in deferred.iter().zip(&mut reports[start..]) {
                if report.pending_selector_requirement()
                    && let Some(baseline) = &run.baseline
                    && let Err(message) = super::sdk::apply_baseline(report, baseline)
                {
                    report.fail(Failure::stage(FailureSubject::Baseline, message));
                }
                groups.retain_first(report);
                on_file(Some(input), report)?;
            }
        }
        if let Some((input, error)) = fixes.lost_references {
            let mut report = failed(&input, error);
            on_file(Some(&input), &mut report)?;
            reports.push(report);
        }
        if let Some(file_sets) = file_sets.as_ref() {
            for (input, mut report) in run.unchecked(file_sets) {
                on_file(Some(&input), &mut report)?;
                reports.push(report);
            }
            let mut records = file_sets.report();
            on_file(None, &mut records)?;
            reports.push(records);
        }
        let mut report = RunReport::merge_all(reports);
        if let Some(baseline) = &run.baseline {
            report.baseline_usage = Some(baseline.review(&report, |rule, file_set| {
                verify_baseline_rule(&host, rule, file_set)
            }));
        }
        Ok(RunOutcome {
            report,
            skips,
            host,
        })
    }

    async fn run_file_sets(&self) -> Result<Option<FileSetRun>, String> {
        if self.due.rules.is_empty() {
            return Ok(None);
        }
        let options = FileSetOptions {
            references: self.references.as_ref(),
            texts: &self.texts,
            display: &|path| display_name(&self.base, path),
            planning: self.planning,
        };
        self.host
            .run_file_sets(&self.due.rules, &options, &self.cancel)
            .await
            .map(Some)
    }

    /// The results for the files that the file-set rules reported and no input
    /// named. A file that the configuration can't resolve fails alone.
    fn unchecked(&self, file_sets: &FileSetRun) -> Vec<(RunInput, RunReport)> {
        let checked: Vec<_> = self
            .inputs
            .iter()
            .filter_map(|selected| selected.input.path())
            .map(Path::to_path_buf)
            .collect();
        let mut reports = Vec::new();
        for path in file_sets.unchecked(&checked) {
            let key = display_name(&self.base, &path);
            let input = RunInput::File {
                base: self.base.clone(),
                absolute: path.clone(),
                display: key.clone(),
                key,
            };
            let report = file_sets
                .file(&self.host, &path, None)
                .and_then(|found| self.finish(&input, found.into_report()));
            let report = report.unwrap_or_else(|error| failed(&input, error));
            reports.push((input, report));
        }
        reports
    }

    async fn check_input(
        &self,
        selected: &SelectedInput,
        file_sets: Option<&FileSetRun>,
    ) -> RunReport {
        let input = &selected.input;
        if self.cancel.cancelled() {
            return failed(input, "cancelled".into());
        }
        let error = match self.check_file(selected, file_sets).await {
            Ok(report) => return report,
            Err(error) => error,
        };
        let mut report = failed(input, error);
        // Keep what the file-set rules found in the file.
        let fixed_text = selected.fixed.as_deref();
        let found = match (file_sets, input.path()) {
            (Some(file_sets), Some(path)) => file_sets
                .file(&self.host, path, fixed_text)
                .and_then(|found| self.finish(input, found.into_report())),
            _ => return report,
        };
        match found {
            Ok(found) => report = report.combine(found),
            Err(error) => report.fail(Failure::stage(FailureSubject::Input, error)),
        }
        report
    }

    async fn check_file(
        &self,
        SelectedInput {
            input,
            rules,
            rejected,
            format,
            incoming,
            fixed,
        }: &SelectedInput,
        file_sets: Option<&FileSetRun>,
    ) -> Result<RunReport, String> {
        if let Some(reason) = rejected {
            return Err(reason.clone());
        }
        let path = input.path();
        if *incoming && let Some(path) = path {
            self.reads.note(path);
        }
        let text = fixed
            .clone()
            .or_else(|| path.and_then(|path| self.texts.get(path)));
        let format = format
            .clone()
            // A misspelled path is a missing file, whatever its extension.
            .map_err(|error| match path.map(std::fs::metadata) {
                Some(Err(missing)) if text.is_none() => missing.to_string(),
                _ => error,
            })?;
        let models = match (&self.reuse, path) {
            (Some((baseline, models)), Some(path))
                if !rules.builtin.iter().any(|rule| rule.reference.is_some())
                    && baseline.unchanged(path)? =>
            {
                models
            }
            _ => &self.models,
        }
        .for_file(input);
        // A website capture is a directory, so only it skips reading file bytes.
        let capture;
        let bytes: Arc<[u8]>;
        let mut admission = None;
        let content = if format.is_capture() {
            let path = path.ok_or("a website capture is a directory, not standard input")?;
            capture = website_inputs::load(path)?;
            FileInput::Capture(&capture)
        } else {
            // Reserve memory before reading, so waiting files stay on disk.
            if let Some(path) = path
                && !rules.workers.is_empty()
            {
                admission = Some(
                    self.host
                        .admit(
                            path,
                            text.as_ref().map(|text| text.len() as u64),
                            &rules.workers,
                            &self.cancel,
                        )
                        .await,
                );
            }
            bytes = match text {
                Some(text) => text,
                None => read(input)?.into(),
            };
            FileInput::Bytes(&bytes)
        };
        let file_sets = match (file_sets, path) {
            (Some(file_sets), Some(path)) => {
                Some(file_sets.file(&self.host, path, fixed.as_deref())?)
            }
            _ => None,
        };
        let workers = WorkerInputs {
            rules: &rules.workers,
            path,
            admission,
            planning: self.planning,
        };
        // Without a model, a rule whose type only a model could decide can't run here.
        let untyped = self
            .without_classifier(input, format, content, rules)
            .await?;
        let (rules, gate) = match &untyped {
            Some((rules, gate)) => (rules, Some(gate)),
            None => (rules, None),
        };
        let file = FileCheck {
            input,
            format,
            content,
            rules,
            workers,
            gate,
            file_sets: file_sets.as_ref(),
        };
        let report = self.lint(file, &models).await?;
        self.finish(input, report)
    }

    /// Decide the file's type when no model can, and leave out the rules that it keeps
    /// undecided. `None` means that a model can decide.
    async fn without_classifier(
        &self,
        input: &RunInput,
        format: Format,
        content: FileInput<'_>,
        rules: &Selected,
    ) -> Result<Option<(Selected, TypeGate)>, String> {
        let Models {
            provider: None,
            classifier: None,
        } = &self.models
        else {
            return Ok(None);
        };
        let types = FileTypes {
            config: self.host.configuration(),
            path: input.path(),
            gate: None,
        };
        let services = self.services(&self.models);
        let mut gate = type_gate(types, format, content, rules, services).await?;
        let mut rules = rules.clone();
        rules.left_out.extend(gate.skip_unclassified());
        gate.unshown = !self.shows_skips;
        Ok(Some((rules, gate)))
    }

    /// Run core's checks of one file with this run's services (ADR 0055).
    async fn lint(&self, file: FileCheck<'_>, models: &Models) -> Result<RunReport, String> {
        let FileCheck {
            input,
            format,
            content,
            rules,
            workers,
            gate,
            file_sets,
        } = file;
        let path = input.path();
        let config = self.host.configuration();
        // Finding the checkout runs Git, so do it only for a rule that reads links.
        let reader = path
            .filter(|_| rules.builtin.iter().any(reads_links))
            .map(|path| {
                self.checkout
                    .reader(path, input.display(), format)
                    .map(|reader| reader.with_plan(&self.inputs))
            });
        let linked = reader.as_ref().map(|reader| match reader {
            Ok(reader) => Ok(reader.inputs()),
            Err(message) => Err(message.as_str()),
        });
        let selection = config.structured(path)?;
        let mut services = self.services(models);
        let scoped = services.extractors.and_then(|extractors| {
            let trace = extractors.diagnostics.as_ref()?.for_artifact(input.key());
            let mut scoped = extractors.clone();
            if let Some(cache) = &mut scoped.views {
                cache.diagnostics = Some(trace.clone());
            }
            scoped.diagnostics = Some(trace);
            Some(scoped)
        });
        services.extractors = scoped.as_ref().or(services.extractors);
        views::lint_file(
            FileRequest {
                format,
                input: content,
                rules: &rules.builtin,
                selection: &selection,
                types: Some(FileTypes { config, path, gate }),
                project: self.references.as_ref().map(|references| match references {
                    Ok(references) => references.project(path),
                    Err(reason) => Err(reason.as_str()),
                }),
                linked,
                left_out: &rules.left_out,
                unread_is_reported: rules.unread_is_reported,
                file_sets,
                workers: Some(workers),
            },
            services,
            &self.cancel,
        )
        .await
    }

    fn services<'a>(&'a self, models: &'a Models) -> HostServices<'a> {
        HostServices {
            provider: models.provider.as_ref(),
            classifier: models.classifier.as_ref(),
            urls: self.network.as_ref().map(|network| &*network.urls),
            issues: self.network.as_ref().map(|network| &*network.issues),
            extractors: Some(self.host.extractors()),
            plugins: Some(&self.host),
        }
    }

    /// Name the report after `input`, and apply its severity, confidence, and
    /// baseline policy.
    fn finish(&self, input: &RunInput, mut report: RunReport) -> Result<RunReport, String> {
        if self.planning {
            report.mark_planned();
        }
        let policy = self.host.configuration().finding_policy(input.path())?;
        let baseline = self
            .baseline
            .as_ref()
            .filter(|_| !report.pending_selector_requirement());
        super::sdk::resolve_report(&mut report, input.key(), &policy, baseline);
        Ok(report)
    }
}

fn verify_baseline_rule(host: &Host, rule: &str, file_set: bool) -> Result<(), &'static str> {
    if let Some(definition) = host.registry.get(rule) {
        let metadata = definition.metadata();
        if metadata.needs(RuleService::DecisionModel) {
            return Err("model judgments can vary");
        }
        if metadata.locality() != crate::rules::Locality::Project
            && metadata.services() == RuleServices::NONE
        {
            return Ok(());
        }
    } else if let Ok(worker) = host.rule_definition(rule) {
        if !worker.services.is_empty() {
            return Err("model judgments can vary");
        }
        if file_set {
            return Ok(());
        }
    }
    Err("rule dependencies cannot be verified")
}

/// Why a blocking task ended early. It leaves out the task's number, so that one panic has
/// the same message in the fixes and in the check.
fn stopped(error: tokio::task::JoinError) -> String {
    let panic = match error.try_into_panic() {
        Ok(panic) => panic,
        Err(error) => return format!("file worker failed: {error}"),
    };
    let message = panic
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| panic.downcast_ref::<&str>().copied());
    match message {
        Some(message) => format!("file worker panicked: {message}"),
        None => "file worker panicked".into(),
    }
}

/// Record why a file wasn't fixed, unless its check already failed for that reason.
fn fail_fix(report: &mut RunReport, message: String) {
    let known = report.artifacts().iter().any(|artifact| {
        let mut failures = artifact.failures().iter();
        failures.any(|failure| {
            // The fix loop gives a lone failure as `path: subject: message`.
            failure.message == message
                || message.ends_with(&format!(": {}: {failure}", failure.subject))
        })
    });
    if !known {
        report.fail(Failure::stage(FailureSubject::Fix, message));
    }
}

/// One input's content, and the rules to run on it.
struct FileCheck<'a> {
    input: &'a RunInput,
    format: Format,
    content: FileInput<'a>,
    rules: &'a Selected,
    workers: WorkerInputs<'a>,
    /// Which rules the file's type lets run, when that's already known.
    gate: Option<&'a TypeGate>,
    file_sets: Option<&'a FileSetResult>,
}

const NOT_EDITABLE: &str = "image, PDF, and DOCX inputs have no editable text source";

/// Whether fixes can edit `input`. The check of an unknown format says why it fails.
fn is_editable(host: &Host, input: &RunInput) -> bool {
    host.configuration()
        .format(host.named_format.as_deref(), input.path())
        .map_or(true, Format::is_text)
}

/// Reject a plan whose rules call a model that the host didn't connect.
fn require_models(
    host: &Host,
    inputs: &[SelectedInput],
    provider: bool,
    workers: bool,
) -> Result<(), String> {
    for SelectedInput { rules, .. } in inputs {
        if !provider
            && let Some(rule) = rules.builtin.iter().find(|rule| {
                let metadata = rule.metadata();
                metadata.needs(RuleService::DecisionModel) || metadata.needs(RuleService::WebSearch)
            })
        {
            return Err(format!("{}: no decision model is connected", rule.id()));
        }
        if !workers && !matches!(host.programs(), ConfiguredPrograms::Blocked { .. }) {
            for rule in &rules.workers {
                if host.calls_models(rule)? {
                    return Err(format!("{}: no model service is connected", rule.id()));
                }
            }
        }
    }
    Ok(())
}

fn read(input: &RunInput) -> Result<Vec<u8>, String> {
    let Some(path) = input.path() else {
        let mut bytes = Vec::new();
        std::io::stdin()
            .read_to_end(&mut bytes)
            .map_err(|error| error.to_string())?;
        return Ok(bytes);
    };
    read_stable(path, u64::MAX)
}

/// Whether `rule` reads the files that the checked file links.
fn reads_links(rule: &Rule) -> bool {
    rule.metadata().analysis() == Analysis::LinkedSource
}

/// A report for `input` whose check failed before any rule ran.
fn failed(input: &RunInput, message: String) -> RunReport {
    let mut report = RunReport::new(Vec::new(), false);
    report.fail(Failure::stage(FailureSubject::Input, message));
    report.identify(input.key());
    report
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic, reason = "test fixtures")]
mod tests {
    use super::stopped;

    #[tokio::test]
    async fn one_panic_has_one_message_in_every_task() {
        for value in [1, 2] {
            let task = tokio::spawn(async { panic!("no rule: {}", "x") });
            let message = stopped(task.await.unwrap_err());
            assert_eq!(message, "file worker panicked: no rule: x", "task {value}");
        }
    }
}
