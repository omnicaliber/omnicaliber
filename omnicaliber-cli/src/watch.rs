//! Opt-in `--watch` loop that re-runs the one-shot per-file pipeline on edits.
//!
//! Watch is a trigger, not an optimization: every cycle re-reads, re-parses, and
//! re-checks the final files, so a cycle's findings equal a fresh one-shot run.
//! The latency win comes from the persisted decision cache, which this loop keeps
//! warm in-process across cycles (see [`super::prepare_run`]); an edit that
//! leaves a sentence's submitted text unchanged reuses its judgment with no remote
//! call. Config is re-read every cycle, and the loop watches each file that the
//! configuration makes a check depend on, so a stale ruleset is never served. The
//! code that reads linked files and project inputs logs each path, and the loop
//! watches those too (see [`ReadLog`]). A worker can also read things that no one
//! declared, and a file outside the log can change a project inventory, so those
//! runs repeat after an idle interval. A superseding edit or Ctrl-C cancels the
//! in-flight cycle through a per-cycle [`Cancellation`]: cancellable work (the
//! remote decision request, a worker, a subprocess-backed OCR extraction) aborts,
//! while non-cancellable in-process extraction (PDF parsing) runs to completion
//! and has its result discarded. See [ADR 0011] for the contract.
//!
//! [ADR 0011]: ../../docs/decisions/0011-resident-core-cancellation.md
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    ffi::OsString,
    io::{self, Write},
    path::{Path, PathBuf},
    time::Duration,
};

use futures_util::{
    FutureExt,
    future::{BoxFuture, Shared},
};
use notify::{
    Config, ErrorKind, EventKind, PathOp, PollWatcher, Watcher,
    event::{AccessKind, AccessMode, ModifyKind},
};
use tokio::sync::mpsc::UnboundedReceiver;

use super::{Arguments, OutputFormat, Presentation};
use omnicaliber_core::accounting::Account;
use omnicaliber_core::cancellation::Cancellation;
use omnicaliber_core::execution::run::{
    Run, RunOutcome, RunSettings, SelectedInput, read_log::ReadLog,
};
use omnicaliber_core::{
    execution::{rule_executor::Executor, run_input::RunInput},
    plugins::FileSetRule,
    texts::Texts,
};

type Events = UnboundedReceiver<notify::Result<notify::Event>>;

/// Watched directories mapped to the file names we care about inside them.
type Targets = HashMap<PathBuf, HashSet<OsString>>;

/// Resolves for every clone once Ctrl-C arrives.
type Interrupt = Shared<BoxFuture<'static, Result<(), String>>>;

/// Listen for the whole session. A listener that starts only when the loop waits
/// misses a Ctrl-C that arrives while a cycle prepares or prints.
fn interrupt() -> Interrupt {
    let signal = tokio::spawn(tokio::signal::ctrl_c());
    async move {
        signal
            .await
            .map_err(io::Error::from)
            .flatten()
            .map_err(|error| format!("cannot listen for interrupt: {error}"))
    }
    .boxed()
    .shared()
}

/// Run the watch session on `selected` inputs, resolved from `cwd`, until the user
/// interrupts it with Ctrl-C.
pub(crate) async fn run(
    args: Arguments,
    selected: super::PreparedInputs,
    cwd: PathBuf,
    network: super::Network,
) -> Result<u8, String> {
    let super::PreparedInputs {
        inputs,
        named_keys,
        whole_project,
        discovery_notes: discovery,
        loaded,
        ..
    } = selected;
    if args.verbose || discovery.failed() {
        discovery.print(&args, None);
    }
    if discovery.failed() {
        return Ok(2);
    }
    if !super::can_watch(&args, &inputs, loaded.as_ref())? {
        return Ok(0);
    }
    drop(loaded);
    let budget = Budget::open(&args)?;
    let mut observed = Observed::new(&args, &inputs)?;
    while observed.extend(dependencies(&args)?)? {}
    eprintln!(
        "omnicaliber: watching {} path(s); press Ctrl-C to stop",
        inputs.len()
    );
    let mut session = Session {
        discovery: (!args.verbose).then_some(discovery),
        interrupt: interrupt(),
        active: super::config_file::find(args.config.as_deref(), &cwd)?.path,
        args,
        inputs,
        named_keys,
        whole_project,
        cwd,
        network,
        budget,
        cache: super::model_services::SharedCache::default(),
        skips: Vec::new(),
        reads: ReadLog::recording(),
        refreshes: false,
        reporter_noted: false,
        reported: String::new(),
    };
    let ended = session.repeat(&mut observed).await;
    let account = session.budget.as_ref().map(|budget| &budget.account);
    super::write_accounting(
        &session.args,
        account,
        &session.cache,
        super::AccountingOutput::SessionLedger,
        None,
    )
    .await?;
    ended.map(|()| 0)
}

enum Outcome {
    /// The cycle ran to completion, and reported unless a change made it stale.
    Completed,
    /// The same, but it read files that weren't watched yet, so they may have
    /// changed since.
    Unwatched,
    /// A superseding edit arrived mid-cycle; in-flight work was cancelled.
    Superseded,
    /// Ctrl-C arrived; the session should end.
    Interrupted,
}

/// One spending account for the whole session, and the assumptions behind it.
struct Budget {
    path: PathBuf,
    source: String,
    account: Account,
}

impl Budget {
    fn open(args: &Arguments) -> Result<Option<Self>, String> {
        let (Some(path), Some(account)) = (&args.budget, super::read_account(args)?) else {
            return Ok(None);
        };
        Ok(Some(Self {
            source: Self::read(path)?,
            path: path.clone(),
            account,
        }))
    }

    fn read(path: &Path) -> Result<String, String> {
        std::fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))
    }

    /// The session's account. New assumptions can't apply to money already
    /// counted under the old ones.
    fn account(&self) -> Result<&Account, String> {
        if Self::read(&self.path)? == self.source {
            return Ok(&self.account);
        }
        Err(format!(
            "{}: the budget changed; restart the session to use it",
            self.path.display()
        ))
    }
}

/// What lasts from one cycle to the next.
struct Session {
    discovery: Option<super::DiscoveryNotes>,
    interrupt: Interrupt,
    /// The configuration file that the last cycle used, or `None` for the defaults.
    active: Option<PathBuf>,
    args: Arguments,
    inputs: Vec<RunInput>,
    named_keys: HashSet<String>,
    whole_project: bool,
    /// The working directory that `inputs` were resolved from.
    cwd: PathBuf,
    network: super::Network,
    budget: Option<Budget>,
    cache: super::model_services::SharedCache,
    skips: Vec<String>,
    /// What the cycles' checks read besides their inputs and `dependencies`.
    reads: ReadLog,
    /// Whether the last prepared cycle depends on files that can't be watched: it
    /// ran worker rules, format adapters, or rules that read project inputs.
    refreshes: bool,
    reporter_noted: bool,
    /// The last report or error, so an idle refresh prints only a different one.
    reported: String,
}

impl Session {
    /// Run cycles until Ctrl-C.
    async fn repeat(&mut self, observed: &mut Observed) -> Result<(), String> {
        let mut refreshing = false;
        loop {
            match self.cycle(observed, refreshing).await? {
                // A finished cycle idles until the next change; a superseded one re-runs now.
                Outcome::Completed => {
                    let refreshes = self.refreshes || observed.misses_changes();
                    tokio::select! {
                        () = observed.change() => refreshing = false,
                        () = self.idle_refresh(refreshes) => refreshing = true,
                        signal = self.interrupt.clone() => return signal,
                    }
                }
                Outcome::Unwatched => refreshing = true,
                Outcome::Superseded => refreshing = false,
                Outcome::Interrupted => return Ok(()),
            }
        }
    }

    /// Resolve when the checks are due to run again without an observed change.
    async fn idle_refresh(&self, refreshes: bool) {
        if refreshes {
            tokio::time::sleep(Duration::from_secs(self.args.watch.refresh_seconds)).await;
        } else {
            std::future::pending::<()>().await;
        }
    }

    /// Say so when another configuration file, or none, has become active.
    fn announce_configuration(&mut self) {
        // `prepare` reports a search that fails.
        let Ok(found) = super::config_file::find(self.args.config.as_deref(), &self.cwd) else {
            return;
        };
        if found.path != self.active {
            match (&found.path, found.notice) {
                (Some(path), _) => {
                    eprintln!("omnicaliber: configuration is now {}", path.display());
                }
                (None, notice) => eprintln!("{}", notice.unwrap_or_default()),
            }
            self.active = found.path;
        }
    }

    /// Run a single cycle, cancelling it if a superseding change or Ctrl-C arrives.
    async fn cycle(
        &mut self,
        observed: &mut Observed,
        refreshing: bool,
    ) -> Result<Outcome, String> {
        // Look again after watching new files, because they may have changed
        // before the watch began.
        while observed.extend(dependencies(&self.args)?)? {}
        self.announce_configuration();
        // Shared with this cycle's extraction and decision work (baked into the
        // backend and provider by `prepare`) so raising it aborts cancellable work.
        let cancel = Cancellation::default();
        // `change` already drains the triggering save's debounce window, so
        // the channel is quiet here; draining again risks dropping a notification for
        // an edit whose bytes are not yet on disk, which would then never be checked.
        let prepared = match self.prepare(&cancel).await {
            Ok(prepared) => prepared,
            // Keep watching through a transient failure (missing credentials, a config
            // saved mid-edit); watching the config file re-triggers once it is fixed.
            Err(error) => {
                self.report_error(error, refreshing);
                return self.observe_reads(observed);
            }
        };
        let finished = {
            let driver = super::url_progress::during(
                self.network.urls.progress(),
                self.args.output.min_severity(),
                &cancel,
                Box::pin(drive(prepared)),
            );
            tokio::pin!(driver);
            tokio::select! {
                biased;
                report = &mut driver => report,
                () = observed.change() => {
                    return Ok(discard(&cancel, driver, Outcome::Superseded).await);
                }
                signal = self.interrupt.clone() => {
                    signal?;
                    return Ok(discard(&cancel, driver, Outcome::Interrupted).await);
                }
            }
        };
        // A change that arrived while the last check ran makes this report stale.
        // It is still pending, so the session picks it up instead of idling.
        if !observed.has_changed() {
            match finished {
                Ok(finished) => self.emit(finished, refreshing).await?,
                Err(error) => self.report_error(error, refreshing),
            }
        }
        self.observe_reads(observed)
    }

    /// Print what kept a cycle from reporting. An idle refresh doesn't repeat it.
    fn report_error(&mut self, error: String, refreshing: bool) {
        if !refreshing || error != self.reported {
            eprintln!("omnicaliber: {error}");
        }
        self.reported = error;
    }

    /// Watch the files that the finished cycle read, and say whether any was new.
    fn observe_reads(&self, observed: &mut Observed) -> Result<Outcome, String> {
        Ok(if observed.observe(self.reads.take(), Need::Read)? {
            Outcome::Unwatched
        } else {
            Outcome::Completed
        })
    }

    /// Re-read config, plan the rules, and prepare the run for one cycle.
    /// The warm decision cache is reused across cycles. `cancel` is baked into the
    /// backend and provider so this cycle's extraction and decisions abort when it
    /// is raised.
    async fn prepare(&mut self, cancel: &Cancellation) -> Result<Prepared, String> {
        let loaded = super::read_config(&self.args)?;
        if let Some(options) = super::worktree_cache::change(&self.args, &loaded.0.cache).await? {
            self.network = super::network_at(&options, &self.cwd)?;
            self.cache = super::model_services::SharedCache::default();
            self.args.host.cache.network = options;
        }
        let args = &self.args;
        let account = self.budget.as_ref().map(Budget::account).transpose()?;
        let super::PreparedRun { plan, models } =
            super::prepare_run(args, &self.inputs, Some(loaded), account, &self.cache, None)
                .await?;
        let host = plan.host();
        let adapted = |input: &RunInput| {
            host.configuration()
                .uses_format_adapter(args.format.as_deref(), input.path())
        };
        let reads_project = |rule: &omnicaliber_core::rules::Rule| {
            matches!(rule.executor(), Executor::ProjectRelationships(_))
        };
        self.refreshes = plan.searches_links()
            || plan.inputs().iter().any(|SelectedInput { rules, .. }| {
                rules.plugin_rules().next().is_some() || rules.builtin.iter().any(reads_project)
            })
            || !plan.file_sets().rules.is_empty()
            || self.inputs.iter().any(adapted);
        if host.has_reporter() && args.output_format.is_none() && !self.reporter_noted {
            eprintln!("omnicaliber: the configured reporter doesn't run in watch mode");
            self.reporter_noted = true;
        }
        let baseline = args
            .baseline
            .as_deref()
            .map(super::baseline::read)
            .transpose()?;
        if args.baseline.is_some() {
            super::file_sets::require_baseline_paths(plan.file_sets(), &self.cwd)?;
        }
        let mut presentation = Presentation::new(args);
        presentation.format.get_or_insert(OutputFormat::Text);
        let streams = presentation.streams(plan.host());
        let settings = RunSettings {
            project_inputs: super::project_inputs(args, plan.host().configuration()),
            base: self.cwd.clone(),
            linked_base: args.base.clone(),
            linked_format: args.format.clone(),
            texts: Texts::default(),
            reads: self.reads.clone(),
            planning: false,
            reuse: None,
            baseline,
            cancel: cancel.clone(),
        };
        Ok(Prepared {
            run: Run::new(plan, models.into_services(self.network.clone()), settings)?,
            presentation,
            streams,
        })
    }

    /// Report one completed cycle: findings to stdout, errors and a summary to
    /// stderr. An idle refresh that changes nothing prints nothing.
    async fn emit(&mut self, mut finished: Finished, refreshing: bool) -> Result<(), String> {
        let report = &mut finished.outcome.report;
        if let Some(discovery) = self.discovery.take() {
            discovery.print(&self.args, Some(report));
        }
        // Edits rarely change which rules apply, so repeat the summary only then.
        let mut summary = super::skip_summary(&self.args, &finished.outcome.skips, report);
        summary.extend(
            super::coverage_warnings(&self.named_keys, report)
                .into_iter()
                .map(|note| note.message),
        );
        if summary != self.skips {
            for line in &summary {
                eprintln!("{}", omnicaliber_core::reporting::escape_lines(line));
            }
            self.skips = summary;
        }
        finished.outcome.skips.record(report);
        let reported = serde_json::to_string(report).map_err(|error| error.to_string())?;
        if refreshing && reported == self.reported {
            return Ok(());
        }
        self.reported = reported;
        if self.args.verbose {
            super::report_views(finished.outcome.host.view_cache());
        }
        for line in super::escaped_errors(report, self.args.verbose)
            .into_iter()
            .chain(
                super::unread_notes(report)
                    .map(|note| omnicaliber_core::reporting::escape_lines(&note)),
            )
        {
            eprintln!("{line}");
        }
        io::stdout()
            .lock()
            .write_all(&finished.output)
            .map_err(|error| error.to_string())?;
        super::write_aggregate(
            &finished.presentation,
            None,
            report,
            self.whole_project,
            None,
            None,
        )
        .await?;
        eprintln!(
            "omnicaliber: {}",
            match report.exit_code() {
                0 => "no findings",
                1 => "findings reported",
                _ => "errors (see above)",
            }
        );
        Ok(())
    }
}

struct Prepared {
    run: Run,
    presentation: Presentation,
    /// Whether findings print as text, and not as one document.
    streams: bool,
}

/// A cycle that ran to its end.
struct Finished {
    outcome: RunOutcome,
    presentation: Presentation,
    /// The findings as text, when they print that way.
    output: Vec<u8>,
}

/// Cancel the cycle and drain its driver before reporting `outcome`.
///
/// Raising `cancel` kills a subprocess-backed extraction and abandons the
/// in-flight decision request; draining then lets a non-cancellable in-process
/// extraction (PDF parsing) finish so no detached task leaks into the next cycle.
/// Either way the findings are dropped: the harness reports the cycle cancelled.
async fn discard(
    cancel: &Cancellation,
    driver: std::pin::Pin<&mut impl Future<Output = Result<Finished, String>>>,
    outcome: Outcome,
) -> Outcome {
    cancel.cancel();
    let _ = driver.await;
    outcome
}

/// Check every input, buffering the output so a cancelled cycle prints nothing.
///
/// The run checks files on blocking threads, so this one stays free to observe a
/// superseding edit and raise the cycle's [`Cancellation`]. The run's services and
/// workers hold that cancellation, so dropping this future isn't what stops them.
async fn drive(prepared: Prepared) -> Result<Finished, String> {
    let Prepared {
        run,
        presentation,
        streams,
    } = prepared;
    let mut output = Vec::new();
    let outcome = run
        .check(|input, report| {
            if let Some(input) = input.filter(|_| streams) {
                output.extend(presentation.render(input, report));
            }
            Ok(())
        })
        .await?;
    Ok(Finished {
        outcome,
        presentation,
        output,
    })
}

/// What a cycle reads besides its inputs.
struct Dependencies {
    paths: Vec<PathBuf>,
    /// The enabled rules that compare files, with their current members.
    file_sets: Vec<FileSetRule>,
}

/// The files that a cycle reads besides its inputs. A configuration that doesn't
/// load contributes what it can, and the cycle reports the error.
fn dependencies(args: &Arguments) -> Result<Dependencies, String> {
    let cwd = std::env::current_dir().map_err(|error| error.to_string())?;
    let mut paths: Vec<_> = args.budget.iter().map(|path| cwd.join(path)).collect();
    if !args.host.no_env_file {
        paths.push(cwd.join(args.host.env_file.as_deref().unwrap_or(Path::new(".env"))));
    }
    // A file that appears closer to the working directory, or the loss of the
    // active one, selects another configuration.
    paths.extend(super::config_file::candidates(args.config.as_deref(), &cwd));
    let mut file_sets = Vec::new();
    if let Ok((config, root)) = super::read_config(args) {
        paths.extend(config.plugin_manifests(&root));
        let host = config
            .compile(&super::composition::registry()?, &root)
            .and_then(|config| {
                omnicaliber_core::plugins::Host::new(
                    config,
                    omnicaliber_core::extractors::ConfiguredPrograms::Allowed,
                )
            });
        paths.extend(
            host.iter()
                .flat_map(omnicaliber_core::plugins::Host::observed_files),
        );
        let requested = super::file_sets::requested(&args.files);
        // The cycle reports a host or a rule that can't be prepared.
        file_sets = host
            .and_then(|host| host.file_sets(&args.selected))
            .unwrap_or_default();
        file_sets.retain(|rule| rule.due(&requested));
        paths.extend(
            file_sets
                .iter()
                .flat_map(FileSetRule::members)
                .map(Path::to_path_buf),
        );
    }
    Ok(Dependencies { paths, file_sets })
}

/// What happens when a path's directory can't be watched.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Need {
    /// The timed refresh stands in. The text of a checked file names these paths,
    /// so they mustn't end the session.
    Read,
    /// The session ends. These are the inputs and what the configuration names.
    Required,
}

/// The files that trigger a cycle. It only grows, so a file that goes missing is
/// still noticed when it returns.
struct Observed {
    paths: BTreeMap<PathBuf, Need>,
    targets: Targets,
    /// Directories of [`Need::Read`] paths that can't be watched.
    unwatched: BTreeSet<PathBuf>,
    /// Paths of the watch errors that already started a cycle.
    failing: BTreeSet<Vec<PathBuf>>,
    /// Rules that a new file in a watched directory can concern.
    file_sets: Vec<FileSetRule>,
    watcher: Box<dyn Watcher + Send>,
    events: Events,
    debounce: Duration,
    /// Whether a file changed since `change` last resolved.
    changed: bool,
}

impl Observed {
    fn new(args: &Arguments, inputs: &[RunInput]) -> Result<Self, String> {
        let (watcher, events) = start_watcher(args.watch.poll)?;
        let mut observed = Self {
            paths: BTreeMap::new(),
            targets: Targets::new(),
            unwatched: BTreeSet::new(),
            failing: BTreeSet::new(),
            file_sets: Vec::new(),
            watcher,
            events,
            debounce: Duration::from_millis(args.watch.debounce_ms),
            changed: false,
        };
        observed.extend(Dependencies {
            paths: inputs
                .iter()
                .filter_map(RunInput::path)
                .map(Path::to_path_buf)
                .collect(),
            file_sets: Vec::new(),
        })?;
        Ok(observed)
    }

    /// Observe what a cycle reads, and say whether any name or directory was new.
    fn extend(&mut self, dependencies: Dependencies) -> Result<bool, String> {
        self.file_sets = dependencies.file_sets;
        self.observe(dependencies.paths, Need::Required)
    }

    /// Observe more files, and say whether any name or directory was new.
    ///
    /// Watch the containing directory, not the file: editors save by writing a
    /// temporary file and renaming it over the original, which replaces the inode
    /// and silences a watch bound to the old file. A non-recursive directory watch
    /// sees the final name and does not recurse into large trees or exhaust handles.
    fn observe(
        &mut self,
        paths: impl IntoIterator<Item = PathBuf>,
        need: Need,
    ) -> Result<bool, String> {
        for path in paths {
            // An edit to a link's target doesn't change the link.
            for path in path.canonicalize().into_iter().chain([path]) {
                let known = self.paths.entry(path).or_insert(need);
                *known = need.max(*known);
            }
        }
        let mut names = Vec::new();
        let mut directories = BTreeMap::new();
        for (path, need) in &self.paths {
            let (directory, name) = match watch_target(path) {
                // A link can lead to `/`, which never changes.
                Err(_) if *need == Need::Read => continue,
                target => target?,
            };
            if !self.targets.contains_key(&directory)
                && (*need == Need::Required || !self.unwatched.contains(&directory))
            {
                let known = directories.entry(directory.clone()).or_insert(*need);
                *known = (*need).max(*known);
            }
            names.push((directory, name));
        }
        self.watch(directories)?;
        let mut added = false;
        for (directory, name) in names {
            if let Some(known) = self.targets.get_mut(&directory) {
                added |= known.insert(name);
            }
        }
        Ok(added)
    }

    /// Watch new directories in one batch, because `FSEvents` rebuilds its whole
    /// stream for each separate call.
    fn watch(&mut self, mut directories: BTreeMap<PathBuf, Need>) -> Result<(), String> {
        let cannot = |directory: &Path, error: &notify::Error| {
            format!("{}: cannot watch: {error}", directory.display())
        };
        // At a limit on watches, the required directories come first.
        let (required, read): (Vec<_>, Vec<_>) = directories
            .iter()
            .partition(|(_, need)| **need == Need::Required);
        let mut batch: Vec<_> = required
            .into_iter()
            .chain(read)
            .map(|(directory, _)| PathOp::watch_non_recursive(directory))
            .collect();
        while !batch.is_empty() {
            let Err(failure) = self.watcher.update_paths(std::mem::take(&mut batch)) else {
                break;
            };
            let error = failure.source;
            // At a limit, the watcher may have stopped without saying so.
            let directory = match failure.origin.map(PathOp::into_path) {
                Some(directory) if !matches!(error.kind, ErrorKind::MaxFilesWatch) => directory,
                _ => return self.watch_required_only(directories, &error),
            };
            let need = directories.remove(&directory);
            let gone = match &error.kind {
                ErrorKind::PathNotFound => true,
                ErrorKind::Io(error) => error.kind() == io::ErrorKind::NotFound,
                _ => false,
            };
            if gone {
                // The next cycle finds what is there now.
                self.changed = true;
                batch = failure.remaining;
            } else if need == Some(Need::Required) {
                return Err(cannot(&directory, &error));
            } else {
                self.leave_unwatched(vec![directory], &error);
                batch = failure.remaining;
            }
        }
        for directory in directories.into_keys() {
            self.targets.entry(directory).or_default();
        }
        Ok(())
    }

    /// Stop watching every directory that only reads need, and start the watcher
    /// again with the required ones, including those in `new`.
    fn watch_required_only(
        &mut self,
        new: BTreeMap<PathBuf, Need>,
        error: &notify::Error,
    ) -> Result<(), String> {
        let required: BTreeSet<_> = self
            .paths
            .iter()
            .filter(|(_, need)| **need == Need::Required)
            .map(|(path, _)| watch_target(path).map(|(directory, _)| directory))
            .collect::<Result<_, _>>()?;
        let known = self.targets.keys().cloned().chain(new.into_keys());
        let (kept, dropped): (BTreeSet<_>, BTreeSet<_>) =
            known.partition(|directory| required.contains(directory));
        if dropped.is_empty() {
            return Err(format!("cannot watch files: {error}"));
        }
        let mut batch: Vec<_> = dropped.iter().map(PathOp::unwatch).collect();
        while let Err(failure) = self.watcher.update_paths(std::mem::take(&mut batch)) {
            // It never started to watch this one.
            batch = failure.remaining;
        }
        // This also restarts a watcher that stopped.
        self.watcher
            .update_paths(kept.iter().map(PathOp::watch_non_recursive).collect())
            .map_err(|failure| format!("cannot watch files: {}", failure.source))?;
        self.targets.retain(|directory, _| kept.contains(directory));
        for directory in kept {
            self.targets.entry(directory).or_default();
        }
        self.leave_unwatched(dropped.into_iter().collect(), error);
        Ok(())
    }

    /// Leave directories to the timed refresh, and say so.
    fn leave_unwatched(&mut self, directories: Vec<PathBuf>, error: &notify::Error) {
        if let Some(first) = directories.first() {
            eprintln!(
                "omnicaliber: cannot watch {} linked director{}, such as {}; checking again at intervals instead: {error}",
                directories.len(),
                if directories.len() == 1 { "y" } else { "ies" },
                first.display(),
            );
        }
        self.unwatched.extend(directories);
    }

    /// Whether files can change without an event, so only a refresh finds out.
    fn misses_changes(&self) -> bool {
        !self.unwatched.is_empty() || !self.failing.is_empty()
    }

    /// Resolve once a watched file changes, draining the debounce window afterwards
    /// so a burst of saves coalesces into the next single cycle. Dropping this
    /// future keeps a change that it already saw.
    async fn change(&mut self) {
        while !self.changed {
            match self.events.recv().await {
                // The watcher is gone: stop triggering, but let Ctrl-C still win.
                None => std::future::pending::<()>().await,
                Some(message) => self.note(message),
            }
        }
        let deadline = tokio::time::Instant::now() + self.debounce;
        while let Ok(Some(message)) = tokio::time::timeout_at(deadline, self.events.recv()).await {
            self.note(message);
        }
        self.changed = false;
    }

    /// Whether a change is waiting for `change` to resolve.
    fn has_changed(&mut self) -> bool {
        while let Ok(message) = self.events.try_recv() {
            self.note(message);
        }
        self.changed
    }

    /// Stop watching directories that the event removes or renames, and say
    /// whether there were any. The system drops a removed directory's watch, so
    /// `extend` must watch its replacement.
    fn forget_removed(&mut self, event: &notify::Event) -> bool {
        if !matches!(
            event.kind,
            EventKind::Remove(_) | EventKind::Modify(ModifyKind::Name(_))
        ) {
            return false;
        }
        let mut forgot = false;
        for path in &event.paths {
            if self.targets.remove(path).is_some() {
                // The watch is usually gone already.
                let _ = self.watcher.unwatch(path);
                forgot = true;
            }
        }
        forgot
    }

    fn note(&mut self, message: notify::Result<notify::Event>) {
        self.changed |= match message {
            Ok(event) => {
                if !self.failing.is_empty() {
                    // It works again, so a later error is news.
                    self.failing.retain(|paths| {
                        !paths
                            .iter()
                            .any(|path| event.paths.iter().any(|changed| changed.starts_with(path)))
                    });
                }
                // Dropped events may have been for watched files.
                let lost = event.need_rescan();
                let moved = self.forget_removed(&event);
                lost || moved || relevant(&event, &self.targets, &self.file_sets)
            }
            // The lost event may have been for a watched file. Polling repeats an
            // error for as long as it lasts, so only the first starts a cycle.
            Err(error) => {
                let first = error.paths.is_empty() || self.failing.insert(error.paths.clone());
                if first {
                    eprintln!("omnicaliber: watch error; checking again: {error}");
                }
                first
            }
        };
    }
}

/// The existing directory to watch for `path`, and the name to match in it. When
/// the parent is missing, that is the first missing directory's name.
fn watch_target(path: &Path) -> Result<(PathBuf, OsString), String> {
    let mut target = path;
    loop {
        let Some(parent) = target.parent() else {
            return Err(format!(
                "{}: cannot watch a path without a file name",
                path.display()
            ));
        };
        // A path that ends in `..` has no name of its own.
        if let Some(name) = target.file_name()
            && let Ok(directory) = std::fs::canonicalize(parent)
            && directory.is_dir()
        {
            return Ok((directory, name.to_os_string()));
        }
        target = parent;
    }
}

fn start_watcher(poll: bool) -> Result<(Box<dyn Watcher + Send>, Events), String> {
    let (sender, receiver) = tokio::sync::mpsc::unbounded_channel();
    let handler = move |event| {
        // The receiver is dropped only as the session ends; a failed send is benign.
        let _ = sender.send(event);
    };
    let watcher: Box<dyn Watcher + Send> = if poll {
        // Native events are silent on many Docker bind mounts and network drives.
        Box::new(
            PollWatcher::new(
                handler,
                Config::default().with_poll_interval(Duration::from_secs(1)),
            )
            .map_err(|error| format!("cannot start poll watcher: {error}"))?,
        )
    } else {
        Box::new(
            notify::recommended_watcher(handler)
                .map_err(|error| format!("cannot start file watcher: {error}"))?,
        )
    };
    Ok((watcher, receiver))
}

/// A watched file changed when an event path sits in a watched directory under a
/// name we were asked to check, or one that a file-set rule's patterns match. A
/// cycle reads those files, so reads don't count.
fn relevant(event: &notify::Event, directories: &Targets, file_sets: &[FileSetRule]) -> bool {
    let read = matches!(event.kind, EventKind::Access(kind)
        if kind != AccessKind::Close(AccessMode::Write));
    !read
        && event
            .paths
            .iter()
            .any(|path| match (path.parent(), path.file_name()) {
                (Some(parent), Some(name)) => directories.get(parent).is_some_and(|names| {
                    names.contains(name) || file_sets.iter().any(|rule| rule.matches(path))
                }),
                _ => false,
            })
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "test fixtures")]
mod tests {
    use super::*;
    use notify::{
        Event,
        event::{Flag, RemoveKind},
    };
    use std::future::Future;

    #[derive(Debug, Default)]
    struct CountingOcr(std::sync::atomic::AtomicUsize);

    impl omnicaliber_core::plugins::Component for CountingOcr {
        fn ocr_cache_dependencies(
            &self,
            _: &Cancellation,
        ) -> Result<Option<serde_json::Value>, String> {
            Ok(Some(serde_json::json!("embedded")))
        }

        fn invoke(
            &self,
            request: serde_json::Value,
            _: &Cancellation,
        ) -> Result<serde_json::Value, String> {
            assert_eq!(request["operation"], "image-ocr");
            assert_eq!(request["language"], "eng");
            assert!(self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 2);
            Ok(serde_json::json!({
                "id":"ocr","version":"1.0.0","protocol":2,"request":1,"export":"glyph",
                "result":{"snapshot":request["snapshot"],"complete":true,"schema":"recognition@1",
                    "view":{"width":10,"height":10,"words":[
                        {"text":"one—two","line":1,"confidence":94,
                         "bounds":{"x":1,"y":2,"width":7,"height":5}}
                    ]}}
            }))
        }
    }

    async fn ocr_cycle(session: &mut Session) -> anyhow::Result<Finished> {
        let prepared = session
            .prepare(&Cancellation::default())
            .await
            .map_err(anyhow::Error::msg)?;
        let finished = drive(prepared).await.map_err(anyhow::Error::msg)?;
        assert_eq!(
            finished.outcome.report.exit_code(),
            1,
            "{:?}",
            finished.outcome.report
        );
        Ok(finished)
    }

    fn ocr_finding(run: &Finished) -> serde_json::Value {
        let found = run
            .outcome
            .report
            .artifacts()
            .iter()
            .flat_map(omnicaliber_core::execution::run_results::ArtifactReport::findings)
            .next()
            .expect("OCR finding");
        serde_json::json!(found)
    }

    #[tokio::test]
    async fn component_ocr_survives_watch_edits() -> anyhow::Result<()> {
        use clap::Parser as _;
        use std::sync::{Arc, atomic::Ordering::Relaxed};
        let dir = tempfile::tempdir()?;
        let cwd = dir.path().canonicalize()?;
        let doc = cwd.join("paper.docx");
        let note = cwd.join("note.md");
        let config = cwd.join("omnicaliber.json");
        let mut bytes = include_bytes!("../../examples/embedded-images/pie-chart.docx").to_vec();
        std::fs::write(&doc, &bytes)?;
        std::fs::write(&note, "before")?;
        std::fs::write(
            &config,
            r#"{"rules":{"omnicaliber/no-em-dash":{"severity":"error","derivations":["docx-embedded-images","image-ocr"]}}}"#,
        )?;
        let mut args = Arguments::try_parse_from([
            "check",
            "--watch",
            "--no-env-file",
            "--rule",
            "omnicaliber/no-em-dash",
            "paper.docx",
            "note.md",
        ])?;

        args.config = Some(config);
        args.host.cache.network.cache_dir = Some(cwd.join("cache"));
        let counter = Arc::new(CountingOcr::default());
        args.installation = Some(crate::sandbox::test_ocr(counter.clone()));
        let inputs = vec![
            RunInput::file(&cwd, Path::new("paper.docx")),
            RunInput::file(&cwd, Path::new("note.md")),
        ];
        let mut session = Session {
            network: crate::network(&args).map_err(anyhow::Error::msg)?,
            active: args.config.clone(),
            whole_project: false,
            named_keys: crate::named_input_keys(&args, &inputs),
            args,
            inputs,
            cwd,
            discovery: None,
            interrupt: interrupt(),
            budget: None,
            cache: Arc::default(),
            skips: vec![],
            reads: ReadLog::recording(),
            refreshes: false,
            reporter_noted: false,
            reported: String::new(),
        };
        let first = ocr_cycle(&mut session).await?;
        std::fs::write(&note, "after")?;
        let warm = ocr_cycle(&mut session).await?;
        assert_eq!(warm.output, first.output);
        assert_eq!(
            warm.outcome
                .host
                .view_cache()
                .map(omnicaliber_core::view_cache::ViewCache::statistics),
            Some((2, 1, 0))
        );
        bytes.extend_from_slice(b"edited");
        std::fs::write(&doc, &bytes)?;
        let edited = ocr_cycle(&mut session).await?;
        let current = ocr_finding(&edited);
        assert_eq!(
            current["origin"]["parent"]["digest"],
            crate::sandbox::digest(&bytes)
        );
        assert_ne!(
            current["origin"]["parent"],
            ocr_finding(&first)["origin"]["parent"]
        );
        assert_eq!(current["fragments"], ocr_finding(&first)["fragments"]);
        assert_eq!(current["fragments"][0]["context"], "one—two");
        assert_eq!(
            current["fragments"][0]["evidence"]["locations"][0]["Pixels"]["bounds"]["width"],
            7
        );
        assert_eq!(
            edited
                .outcome
                .host
                .view_cache()
                .map(omnicaliber_core::view_cache::ViewCache::statistics),
            Some((2, 1, 0))
        );
        assert_eq!(counter.0.load(Relaxed), 1);
        session.args.host.cache.network.no_cache = true;
        let fresh = ocr_cycle(&mut session).await?;
        assert_eq!(ocr_finding(&fresh), current);
        assert_eq!(counter.0.load(Relaxed), 2);
        Ok(())
    }

    type Sender = tokio::sync::mpsc::UnboundedSender<notify::Result<Event>>;

    fn observed() -> (Sender, Observed) {
        let (sender, events) = tokio::sync::mpsc::unbounded_channel();
        let targets = Targets::from([(PathBuf::from("/w"), HashSet::from(["a.md".into()]))]);
        let observed = Observed {
            paths: BTreeMap::new(),
            targets,
            unwatched: BTreeSet::new(),
            failing: BTreeSet::new(),
            file_sets: Vec::new(),
            watcher: Box::new(notify::NullWatcher),
            events,
            debounce: Duration::from_millis(20),
            changed: false,
        };
        (sender, observed)
    }

    fn event(kind: EventKind, path: &str) -> Event {
        Event::new(kind).add_path(path.into())
    }

    const WRITE: EventKind = EventKind::Modify(ModifyKind::Any);

    #[tokio::test]
    async fn a_change_survives_when_the_wait_for_it_is_dropped() {
        let (sender, mut observed) = observed();
        sender.send(Ok(event(WRITE, "/w/a.md"))).expect("queued");
        {
            let change = std::pin::pin!(observed.change());
            let mut context = std::task::Context::from_waker(std::task::Waker::noop());
            assert!(change.poll(&mut context).is_pending(), "still debouncing");
        }
        assert!(observed.has_changed());
        observed.change().await;
        assert!(!observed.has_changed());
    }

    #[tokio::test]
    async fn a_queued_change_is_seen_without_waiting() {
        let (sender, mut observed) = observed();
        assert!(!observed.has_changed());
        sender.send(Ok(event(WRITE, "/w/a.md"))).expect("queued");
        assert!(observed.has_changed());
    }

    #[tokio::test]
    async fn a_watch_error_counts_as_a_change_and_a_read_or_other_file_does_not() {
        let (sender, mut observed) = observed();
        sender.send(Ok(event(WRITE, "/w/b.md"))).expect("queued");
        let read = EventKind::Access(AccessKind::Read);
        sender.send(Ok(event(read, "/w/a.md"))).expect("queued");
        assert!(!observed.has_changed());
        sender
            .send(Err(notify::Error::generic("lost")))
            .expect("queued");
        assert!(observed.has_changed());
    }

    #[tokio::test]
    async fn a_request_to_rescan_counts_as_a_change() {
        let (sender, mut observed) = observed();
        let rescan = Event::new(EventKind::Other).set_flag(Flag::Rescan);
        sender.send(Ok(rescan)).expect("queued");
        assert!(observed.has_changed());
    }

    #[tokio::test]
    async fn a_watch_error_that_repeats_starts_one_cycle() {
        let (sender, mut observed) = observed();
        let fail = || {
            let error = notify::Error::generic("denied").add_path("/w/secret".into());
            sender.send(Err(error)).expect("queued");
        };
        fail();
        fail();
        observed.change().await;
        fail();
        assert!(!observed.has_changed());
        assert!(observed.misses_changes());
        sender
            .send(Ok(event(WRITE, "/w/secret/a.md")))
            .expect("queued");
        assert!(!observed.has_changed());
        assert!(!observed.misses_changes());
        fail();
        assert!(observed.has_changed());
    }

    /// Fails for some names, and beyond a number of directories.
    struct Limited {
        limit: usize,
        watched: BTreeSet<PathBuf>,
    }

    impl Watcher for Limited {
        fn new<F: notify::EventHandler>(_: F, _: Config) -> notify::Result<Self> {
            Err(notify::Error::generic("unused"))
        }
        fn watch(&mut self, path: &Path, _: notify::RecursiveMode) -> notify::Result<()> {
            let name = path.file_name().unwrap_or_default();
            let kind = if name == "denied" {
                ErrorKind::Io(io::ErrorKind::PermissionDenied.into())
            } else if name == "gone" {
                ErrorKind::PathNotFound
            } else if self.watched.len() >= self.limit && !self.watched.contains(path) {
                ErrorKind::MaxFilesWatch
            } else {
                self.watched.insert(path.into());
                return Ok(());
            };
            Err(notify::Error::new(kind))
        }
        fn unwatch(&mut self, path: &Path) -> notify::Result<()> {
            if self.watched.remove(path) {
                Ok(())
            } else {
                Err(notify::Error::watch_not_found())
            }
        }
        fn kind() -> notify::WatcherKind {
            notify::WatcherKind::NullWatcher
        }
    }

    /// A session that can watch `limit` directories, and a way to name a file in
    /// a new one.
    fn limited(root: &tempfile::TempDir, limit: usize) -> (Observed, impl Fn(&str) -> PathBuf) {
        let root = root.path().canonicalize().expect("path");
        let (_, mut observed) = observed();
        observed.targets.clear();
        observed.watcher = Box::new(Limited {
            limit,
            watched: BTreeSet::new(),
        });
        let file = move |name: &str| {
            std::fs::create_dir_all(root.join(name)).expect("created");
            root.join(name).join("a.md")
        };
        (observed, file)
    }

    #[test]
    fn only_a_required_directory_that_cannot_be_watched_ends_the_session() {
        let root = tempfile::tempdir().expect("directory");
        let (mut observed, file) = limited(&root, 9);
        let read = ["denied", "fine", "gone"].map(&file);
        assert_eq!(observed.observe(read.clone(), Need::Read), Ok(true));
        assert_eq!(observed.targets.len(), 1);
        assert_eq!(observed.unwatched.len(), 1);
        assert!(observed.misses_changes());
        // The next cycle looks again for the directory that went away.
        assert!(observed.changed);
        assert_eq!(observed.observe(read, Need::Read), Ok(false));
        // Nothing can be watched for the root itself.
        assert_eq!(
            observed.observe([PathBuf::from("/")], Need::Read),
            Ok(false)
        );
        assert!(observed.observe([file("denied")], Need::Required).is_err());
    }

    #[test]
    fn required_directories_take_the_place_of_linked_ones_at_the_limit() {
        let root = tempfile::tempdir().expect("directory");
        let (mut observed, file) = limited(&root, 2);
        assert_eq!(observed.observe([file("input")], Need::Required), Ok(true));
        assert_eq!(observed.observe([file("a")], Need::Read), Ok(true));
        assert!(!observed.misses_changes());
        assert_eq!(observed.observe([file("config")], Need::Required), Ok(true));
        assert_eq!(observed.targets.len(), 2);
        assert!(observed.misses_changes());
        assert_eq!(observed.observe([file("b")], Need::Read), Ok(false));
        assert_eq!(observed.targets.len(), 2);
        assert!(observed.observe([file("third")], Need::Required).is_err());
    }

    const fn files(paths: Vec<PathBuf>) -> Dependencies {
        Dependencies {
            paths,
            file_sets: Vec::new(),
        }
    }

    #[tokio::test]
    async fn a_removed_directory_is_watched_again_when_it_returns() {
        let root = tempfile::tempdir().expect("directory");
        let directory = root.path().canonicalize().expect("path").join("docs");
        std::fs::create_dir(&directory).expect("created");
        let (sender, mut observed) = observed();
        let file = directory.join("a.md");
        assert!(observed.extend(files(vec![file.clone()])).expect("watched"));
        assert!(!observed.extend(files(Vec::new())).expect("watched"));
        let removed = Event::new(EventKind::Remove(RemoveKind::Folder)).add_path(directory);
        sender.send(Ok(removed)).expect("queued");
        observed.change().await;
        assert!(observed.extend(files(Vec::new())).expect("watched"));
    }
}
