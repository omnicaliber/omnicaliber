//! Opt-in `--watch` loop that re-runs the one-shot per-file pipeline on edits.
//!
//! Watch is a trigger, not an optimization: every cycle re-reads, re-parses, and
//! re-checks the final files, so a cycle's findings equal a fresh one-shot run.
//! The latency win comes from the persisted decision cache, which this loop keeps
//! warm in-process across cycles (see [`super::prepare_rules`]); an edit that
//! leaves a sentence's submitted text unchanged reuses its judgment with no remote
//! call. Config is re-read every cycle, and the loop watches each file that the
//! configuration makes a check depend on, so a stale ruleset is never served. A
//! worker can also read things that no one declared, so a run with worker rules
//! repeats after an idle interval. A superseding edit or Ctrl-C cancels the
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
    sync::{Arc, Mutex},
    time::Duration,
};

use futures_util::{
    FutureExt, StreamExt,
    future::{BoxFuture, Shared},
    stream,
};
use notify::{
    Config, EventKind, PollWatcher, RecursiveMode, Watcher,
    event::{AccessKind, AccessMode, ModifyKind},
};
use tokio::sync::mpsc::UnboundedReceiver;

use super::{Arguments, FileContext, FileResult, OutputFormat, SelectedInput};
use crate::applicability::Applicability;
use omnicaliber_core::accounting::Account;
use omnicaliber_core::cancellation::Cancellation;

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

/// Run the watch session until the user interrupts it with Ctrl-C.
pub(crate) async fn run(args: Arguments, network: super::Network) -> Result<u8, String> {
    let budget = Budget::open(&args)?;
    let mut observed = Observed::new(&args)?;
    while observed.extend(dependencies(&args)?)? {}
    eprintln!(
        "omnicaliber: watching {} path(s); press Ctrl-C to stop",
        args.files.len()
    );
    let cwd = std::env::current_dir().map_err(|error| error.to_string())?;
    let mut session = Session {
        interrupt: interrupt(),
        active: super::config_file::find(args.config.as_deref(), &cwd)?.path,
        args,
        network,
        budget,
        cache: super::model_services::SharedCache::default(),
        skips: Vec::new(),
        runs_workers: false,
        reporter_noted: false,
        reported: String::new(),
    };
    let ended = session.repeat(&mut observed).await;
    let account = session.budget.as_ref().map(|budget| &budget.account);
    super::write_accounting(account, false, &BTreeMap::new(), None, None)?;
    ended.map(|()| 0)
}

enum Outcome {
    /// The cycle ran to completion, and reported unless a change made it stale.
    Completed,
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
    interrupt: Interrupt,
    /// The configuration file that the last cycle used, or `None` for the defaults.
    active: Option<PathBuf>,
    args: Arguments,
    network: super::Network,
    budget: Option<Budget>,
    cache: super::model_services::SharedCache,
    skips: Vec<String>,
    /// Whether the last prepared cycle ran worker rules or format adapters.
    runs_workers: bool,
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
                Outcome::Completed => tokio::select! {
                    () = observed.change() => refreshing = false,
                    () = self.idle_refresh() => refreshing = true,
                    signal = self.interrupt.clone() => return signal,
                },
                Outcome::Superseded => refreshing = false,
                Outcome::Interrupted => return Ok(()),
            }
        }
    }

    /// Resolve when workers are due to run again without an observed change.
    async fn idle_refresh(&self) {
        if self.runs_workers {
            tokio::time::sleep(Duration::from_secs(self.args.watch.refresh_seconds)).await;
        } else {
            std::future::pending::<()>().await;
        }
    }

    /// Say so when another configuration file, or none, has become active.
    fn announce_configuration(&mut self) -> Result<(), String> {
        let cwd = std::env::current_dir().map_err(|error| error.to_string())?;
        // `prepare` reports a search that fails.
        let Ok(found) = super::config_file::find(self.args.config.as_deref(), &cwd) else {
            return Ok(());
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
        Ok(())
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
        self.announce_configuration()?;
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
                if !refreshing || error != self.reported {
                    eprintln!("omnicaliber: {error}");
                }
                self.reported = error;
                return Ok(Outcome::Completed);
            }
        };
        let finished = {
            let driver = drive(&prepared.context, &prepared.inputs, prepared.jobs);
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
            self.emit(&prepared, finished, refreshing).await?;
        }
        Ok(Outcome::Completed)
    }

    /// Re-read config, re-select rules, and rebuild the file context for one cycle.
    /// The warm decision cache is reused across cycles. `cancel` is baked into the
    /// backend and provider so this cycle's extraction and decisions abort when it
    /// is raised.
    async fn prepare(&mut self, cancel: &Cancellation) -> Result<Prepared, String> {
        let args = &self.args;
        let account = self.budget.as_ref().map(Budget::account).transpose()?;
        let super::PreparedRules {
            by_file: rules_by_file,
            models,
            host,
            applicability,
        } = super::prepare_rules(args, None, account, &self.cache).await?;
        let adapted = |path: &PathBuf| {
            host.configuration()
                .uses_format_adapter(args.format.as_deref(), path)
        };
        self.runs_workers = rules_by_file.iter().any(|rules| !rules.workers.is_empty())
            || args.files.iter().any(adapted);
        if host.has_reporter() && args.output_format.is_none() && !self.reporter_noted {
            eprintln!("omnicaliber: the configured reporter doesn't run in watch mode");
            self.reporter_noted = true;
        }
        // Edits rarely change which rules apply, so repeat the summary only then.
        let summary = applicability.summary();
        if summary != self.skips {
            for line in &summary {
                eprintln!("{line}");
            }
            self.skips = summary;
        }
        let references = super::read_project_inputs(args, host.configuration())?;
        let baseline = args
            .baseline
            .as_deref()
            .map(super::baseline::read)
            .transpose()?;
        let inputs = super::select_inputs(args, rules_by_file, args.baseline.is_some())?;
        let jobs = super::worker_count(args.jobs, inputs.len());
        let mut context = FileContext::local().with_options(args, Some(cancel.clone()));
        context.output_format.get_or_insert(OutputFormat::Text);
        context.network = Some(self.network.clone());
        context.set_host(
            host,
            omnicaliber_core::extractors::ConfiguredPrograms::Allowed,
        )?;
        context.use_models(models);
        context.references = references;
        context.baseline = Mutex::new(baseline);
        Ok(Prepared {
            context: Arc::new(context),
            inputs,
            jobs,
            applicability,
        })
    }

    /// Report one completed cycle: findings to stdout, errors and a summary to
    /// stderr. An idle refresh that changes nothing prints nothing.
    async fn emit(
        &mut self,
        prepared: &Prepared,
        mut finished: FileResult,
        refreshing: bool,
    ) -> Result<(), String> {
        let using_baseline = self.args.baseline.is_some();
        let report = &mut finished.report;
        let notes = super::coverage_notes(report);
        prepared
            .applicability
            .record(report, |path| super::input_key(path, using_baseline))?;
        let reported = serde_json::to_string(report).map_err(|error| error.to_string())?;
        if refreshing && reported == self.reported {
            return Ok(());
        }
        self.reported = reported;
        for line in finished.errors().iter().chain(&notes) {
            eprintln!("{line}");
        }
        io::stdout()
            .lock()
            .write_all(&finished.output)
            .map_err(|error| error.to_string())?;
        super::write_aggregate(&prepared.context, &finished.report).await?;
        eprintln!(
            "omnicaliber: {}",
            match finished.report.exit_code() {
                0 => "no findings",
                1 => "findings reported",
                _ => "errors (see above)",
            }
        );
        Ok(())
    }
}

struct Prepared {
    context: Arc<FileContext>,
    inputs: Vec<SelectedInput>,
    jobs: usize,
    applicability: Applicability,
}

/// Cancel the cycle and drain its driver before reporting `outcome`.
///
/// Raising `cancel` kills a subprocess-backed extraction and abandons the
/// in-flight decision request; draining then lets a non-cancellable in-process
/// extraction (PDF parsing) finish so no detached task leaks into the next cycle.
/// Either way the findings are dropped: the harness reports the cycle cancelled.
async fn discard(
    cancel: &Cancellation,
    driver: std::pin::Pin<&mut impl Future<Output = FileResult>>,
    outcome: Outcome,
) -> Outcome {
    cancel.cancel();
    let _ = driver.await;
    outcome
}

/// Check every input, buffering results so a cancelled cycle emits nothing.
///
/// Like the one-shot runner, each file's check runs on a blocking worker so the
/// synchronous extraction inside it cannot block the watcher's runtime thread;
/// the watcher stays free to observe a superseding edit and raise the cycle's
/// [`Cancellation`]. Cancellation then flows through the backend and provider
/// baked into `context`, not through dropping this future.
async fn drive(context: &Arc<FileContext>, inputs: &[SelectedInput], jobs: usize) -> FileResult {
    let mut pending = stream::iter(inputs.iter().map(|(path, key, rules)| {
        let context = Arc::clone(context);
        let (path, key, rules) = (path.clone(), key.clone(), rules.clone());
        async move {
            let runtime = tokio::runtime::Handle::current();
            tokio::task::spawn_blocking(move || {
                runtime.block_on(context.check(&path, &key, &rules))
            })
            .await
            .unwrap_or_else(|error| {
                FileResult::failed("<worker>", format!("file worker failed: {error}"))
            })
        }
    }))
    .buffered(jobs);
    let mut report = FileResult::default();
    while let Some(result) = pending.next().await {
        report.report = report.report.merge(result.report);
        report.output.extend_from_slice(&result.output);
    }
    report
}

/// The files that a cycle reads besides its inputs. A configuration that doesn't
/// load contributes what it can, and the cycle reports the error.
fn dependencies(args: &Arguments) -> Result<Vec<PathBuf>, String> {
    let cwd = std::env::current_dir().map_err(|error| error.to_string())?;
    let mut paths: Vec<_> = args.budget.iter().map(|path| cwd.join(path)).collect();
    if !args.no_env_file {
        paths.push(cwd.join(args.env_file.as_deref().unwrap_or(Path::new(".env"))));
    }
    // A file that appears closer to the working directory, or the loss of the
    // active one, selects another configuration.
    paths.extend(super::config_file::candidates(args.config.as_deref(), &cwd));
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
    }
    // An edit to a link's target doesn't change the link.
    let targets: Vec<_> = paths
        .iter()
        .filter_map(|path| path.canonicalize().ok())
        .collect();
    paths.extend(targets);
    Ok(paths)
}

/// The files that trigger a cycle. It only grows, so a file that goes missing is
/// still noticed when it returns.
struct Observed {
    paths: BTreeSet<PathBuf>,
    targets: Targets,
    watcher: Box<dyn Watcher + Send>,
    events: Events,
    debounce: Duration,
    /// Whether a file changed since `change` last resolved.
    changed: bool,
}

impl Observed {
    fn new(args: &Arguments) -> Result<Self, String> {
        let cwd = std::env::current_dir().map_err(|error| error.to_string())?;
        let (watcher, events) = start_watcher(args.watch.poll)?;
        let mut observed = Self {
            paths: BTreeSet::new(),
            targets: Targets::new(),
            watcher,
            events,
            debounce: Duration::from_millis(args.watch.debounce_ms),
            changed: false,
        };
        observed.extend(args.files.iter().map(|path| cwd.join(path)).collect())?;
        Ok(observed)
    }

    /// Observe more files, and say whether any name or directory was new.
    ///
    /// Watch the containing directory, not the file: editors save by writing a
    /// temporary file and renaming it over the original, which replaces the inode
    /// and silences a watch bound to the old file. A non-recursive directory watch
    /// sees the final name and does not recurse into large trees or exhaust handles.
    fn extend(&mut self, paths: Vec<PathBuf>) -> Result<bool, String> {
        self.paths.extend(paths);
        let mut added = false;
        for path in &self.paths {
            let (directory, name) = watch_target(path)?;
            if !self.targets.contains_key(&directory) {
                self.watcher
                    .watch(&directory, RecursiveMode::NonRecursive)
                    .map_err(|error| format!("{}: cannot watch: {error}", directory.display()))?;
            }
            added |= self.targets.entry(directory).or_default().insert(name);
        }
        Ok(added)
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
                // Dropped events may have been for watched files.
                let lost = event.need_rescan();
                let moved = self.forget_removed(&event);
                lost || moved || relevant(&event, &self.targets)
            }
            // The lost event may have been for a watched file.
            Err(error) => {
                eprintln!("omnicaliber: watch error; checking again: {error}");
                true
            }
        };
    }
}

/// The existing directory to watch for `path`, and the name to match in it. When
/// the parent is missing, that is the first missing directory's name.
fn watch_target(path: &Path) -> Result<(PathBuf, OsString), String> {
    let mut target = path;
    loop {
        let (Some(parent), Some(name)) = (target.parent(), target.file_name()) else {
            return Err(format!(
                "{}: cannot watch a path without a file name",
                path.display()
            ));
        };
        if parent.is_dir() {
            let directory = std::fs::canonicalize(parent).map_err(|error| {
                format!("{}: cannot watch directory: {error}", parent.display())
            })?;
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
/// name we were asked to check. A cycle reads those files, so reads don't count.
fn relevant(event: &notify::Event, directories: &Targets) -> bool {
    let read = matches!(event.kind, EventKind::Access(kind)
        if kind != AccessKind::Close(AccessMode::Write));
    !read
        && event
            .paths
            .iter()
            .any(|path| match (path.parent(), path.file_name()) {
                (Some(parent), Some(name)) => directories
                    .get(parent)
                    .is_some_and(|names| names.contains(name)),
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

    type Sender = tokio::sync::mpsc::UnboundedSender<notify::Result<Event>>;

    fn observed() -> (Sender, Observed) {
        let (sender, events) = tokio::sync::mpsc::unbounded_channel();
        let targets = Targets::from([(PathBuf::from("/w"), HashSet::from(["a.md".into()]))]);
        let observed = Observed {
            paths: BTreeSet::new(),
            targets,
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
    async fn a_removed_directory_is_watched_again_when_it_returns() {
        let root = tempfile::tempdir().expect("directory");
        let directory = root.path().canonicalize().expect("path").join("docs");
        std::fs::create_dir(&directory).expect("created");
        let (sender, mut observed) = observed();
        let file = directory.join("a.md");
        assert!(observed.extend(vec![file.clone()]).expect("watched"));
        assert!(!observed.extend(Vec::new()).expect("watched"));
        let removed = Event::new(EventKind::Remove(RemoveKind::Folder)).add_path(directory);
        sender.send(Ok(removed)).expect("queued");
        observed.change().await;
        assert!(observed.extend(Vec::new()).expect("watched"));
    }
}
