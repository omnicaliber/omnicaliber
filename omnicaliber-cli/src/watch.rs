//! Opt-in `--watch` loop that re-runs the one-shot per-file pipeline on edits.
//!
//! Watch is a trigger, not an optimization: every cycle re-reads, re-parses, and
//! re-checks the final files, so a cycle's findings equal a fresh one-shot run.
//! The latency win comes from the persisted decision cache, which this loop keeps
//! warm in-process across cycles (see [`super::prepare_rules`]); an edit that
//! leaves a sentence's submitted text unchanged reuses its judgment with no remote
//! call. Config is re-read every cycle and the active config file is watched too,
//! so a stale rule set is never served. A superseding edit or Ctrl-C cancels the
//! in-flight cycle through a per-cycle [`Cancellation`]: cancellable work (the
//! remote decision request, a subprocess-backed OCR extraction) aborts, while
//! non-cancellable in-process extraction (PDF parsing) runs to completion and has
//! its result discarded. See [ADR 0011] for the contract.
//!
//! [ADR 0011]: ../../docs/decisions/0011-resident-core-cancellation.md
use std::{
    collections::{HashMap, HashSet},
    ffi::OsString,
    io::{self, Write},
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

use futures_util::{StreamExt, stream};
use notify::{Config, PollWatcher, RecursiveMode, Watcher};
use tokio::sync::mpsc::UnboundedReceiver;

use super::{Arguments, FileContext, FileResult, SelectedInput};
use omnicaliber_core::cancellation::Cancellation;
use omnicaliber_core::decision_cache::DecisionCache;

type Events = UnboundedReceiver<notify::Result<notify::Event>>;

/// Watched directories mapped to the file names we care about inside them.
type Targets = HashMap<PathBuf, HashSet<OsString>>;

/// Run the watch session until the user interrupts it with Ctrl-C.
pub(crate) async fn run(
    args: Arguments,
    urls: Arc<omnicaliber_core::url_fetch::UrlRetrieval>,
) -> Result<u8, String> {
    let cwd = std::env::current_dir().map_err(|error| error.to_string())?;
    let mut targets: Vec<PathBuf> = args.files.iter().map(|path| cwd.join(path)).collect();
    if let Some(config) = super::config_path(&args, &cwd)? {
        targets.push(config);
    }
    // Watch the containing directory, not the file: editors save by writing a
    // temporary file and renaming it over the original, which replaces the inode
    // and silences a watch bound to the old file. A non-recursive directory watch
    // sees the final name and does not recurse into large trees or exhaust handles.
    let directories = group_by_directory(&targets, &cwd)?;
    let (mut watcher, mut events) = start_watcher(args.watch.poll)?;
    for directory in directories.keys() {
        watcher
            .watch(directory, RecursiveMode::NonRecursive)
            .map_err(|error| format!("{}: cannot watch: {error}", directory.display()))?;
    }

    let debounce = Duration::from_millis(args.watch.debounce_ms);
    eprintln!(
        "omnicaliber: watching {} path(s); press Ctrl-C to stop",
        targets.len()
    );
    let mut cache = None;
    loop {
        match cycle(
            &args,
            &mut cache,
            &mut events,
            &directories,
            debounce,
            &urls,
        )
        .await?
        {
            // A finished cycle idles until the next change; a superseded one re-runs now.
            Outcome::Completed => tokio::select! {
                () = wait_for_change(&mut events, &directories, debounce) => {}
                signal = tokio::signal::ctrl_c() => {
                    signal.map_err(|error| format!("cannot listen for interrupt: {error}"))?;
                    break;
                }
            },
            Outcome::Superseded => {}
            Outcome::Interrupted => break,
        }
    }
    Ok(0)
}

enum Outcome {
    /// The cycle ran to completion; its findings are already reported.
    Completed,
    /// A superseding edit arrived mid-cycle; in-flight work was cancelled.
    Superseded,
    /// Ctrl-C arrived; the session should end.
    Interrupted,
}

/// Run a single cycle, cancelling it if a superseding change or Ctrl-C arrives.
async fn cycle(
    args: &Arguments,
    cache: &mut Option<DecisionCache>,
    events: &mut Events,
    directories: &Targets,
    debounce: Duration,
    urls: &Arc<omnicaliber_core::url_fetch::UrlRetrieval>,
) -> Result<Outcome, String> {
    // Shared with this cycle's extraction and decision work (baked into the
    // backend and provider by `prepare`) so raising it aborts cancellable work.
    let cancel = Cancellation::default();
    // `wait_for_change` already drains the triggering save's debounce window, so
    // the channel is quiet here; draining again risks dropping a notification for
    // an edit whose bytes are not yet on disk, which would then never be checked.
    let prepared = match prepare(args, cache, &cancel, urls).await {
        Ok(prepared) => prepared,
        // Keep watching through a transient failure (missing credentials, a config
        // saved mid-edit); watching the config file re-triggers once it is fixed.
        Err(error) => {
            eprintln!("omnicaliber: {error}");
            return Ok(Outcome::Completed);
        }
    };
    let driver = drive(&prepared.context, &prepared.inputs, prepared.jobs);
    tokio::pin!(driver);
    tokio::select! {
        report = &mut driver => {
            emit(&report)?;
            Ok(Outcome::Completed)
        }
        () = wait_for_change(events, directories, debounce) => {
            Ok(discard(&cancel, driver, Outcome::Superseded).await)
        }
        signal = tokio::signal::ctrl_c() => {
            signal.map_err(|error| format!("cannot listen for interrupt: {error}"))?;
            Ok(discard(&cancel, driver, Outcome::Interrupted).await)
        }
    }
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

struct Prepared {
    context: Arc<FileContext>,
    inputs: Vec<SelectedInput>,
    jobs: usize,
}

/// Re-read config, re-select rules, and rebuild the file context for one cycle.
/// The warm decision cache is threaded through `cache` and reused across cycles.
/// `cancel` is baked into the backend and provider so this cycle's extraction and
/// decisions abort when it is raised.
async fn prepare(
    args: &Arguments,
    cache: &mut Option<DecisionCache>,
    cancel: &Cancellation,
    urls: &Arc<omnicaliber_core::url_fetch::UrlRetrieval>,
) -> Result<Prepared, String> {
    let references = args
        .references
        .as_deref()
        .map(super::reference_inputs::ReferenceInputs::read)
        .transpose()?;
    let (rules_by_file, provider, config) = super::prepare_rules(args, None, cache).await?;
    let provider = provider.map(|provider| provider.with_cancellation(cancel.clone()));
    let using_baseline = args.baseline.is_some();
    let baseline = args
        .baseline
        .as_deref()
        .map(super::baseline::read)
        .transpose()?;
    let inputs = super::select_inputs(args, rules_by_file, using_baseline)?;
    let jobs = super::worker_count(args.jobs, inputs.len());
    let context = Arc::new(FileContext {
        urls: Some(urls.clone()),
        planning: args.plan,
        config: Some(config),
        format: args.format,
        language: args.ocr_language.clone(),
        backend: super::ocr_backend(
            args.ocr_command.clone(),
            args.ocr_timeout_seconds,
            Some(cancel.clone()),
        ),
        extractor: args.extraction.backend(Some(cancel.clone())),
        pdf_text: args.pdf.backend(Some(cancel.clone())),
        provider,
        reuse_provider: None,
        git_baseline: None,
        references,
        baseline: Mutex::new(baseline),
        generate_baseline: false,
        display: omnicaliber_core::reporting::FindingFilter {
            minimum: args.min_severity(),
            show_low_confidence: args.show_low_confidence,
            show_accepted: false,
            ..Default::default()
        },
        // Watch streams per-cycle text; aggregate document formats are rejected
        // before reaching this path (see validate_inputs).
        output_format: super::OutputFormat::Text,
        verbose: args.verbose,
    });
    Ok(Prepared {
        context,
        inputs,
        jobs,
    })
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

/// Report one completed cycle: findings to stdout, errors and a summary to stderr.
fn emit(report: &FileResult) -> Result<(), String> {
    for error in report.errors() {
        eprintln!("{error}");
    }
    io::stdout()
        .lock()
        .write_all(&report.output)
        .map_err(|error| error.to_string())?;
    eprintln!(
        "omnicaliber: {}",
        match report.report.exit_code() {
            0 => "no findings",
            1 => "findings reported",
            _ => "errors (see above)",
        }
    );
    Ok(())
}

/// Resolve each target to an existing parent directory and the name to match in it.
fn group_by_directory(targets: &[PathBuf], cwd: &std::path::Path) -> Result<Targets, String> {
    let mut directories: Targets = HashMap::new();
    for target in targets {
        let parent = target
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or(cwd);
        let name = target
            .file_name()
            .ok_or_else(|| {
                format!(
                    "{}: cannot watch a path without a file name",
                    target.display()
                )
            })?
            .to_os_string();
        let directory = std::fs::canonicalize(parent)
            .map_err(|error| format!("{}: cannot watch directory: {error}", parent.display()))?;
        directories.entry(directory).or_default().insert(name);
    }
    Ok(directories)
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

/// Resolve once a watched file changes, draining the debounce window afterwards so
/// a burst of saves coalesces into the next single cycle.
async fn wait_for_change(events: &mut Events, directories: &Targets, debounce: Duration) {
    loop {
        match events.recv().await {
            // The watcher is gone: stop triggering, but let Ctrl-C still win.
            None => std::future::pending::<()>().await,
            Some(Err(error)) => eprintln!("omnicaliber: watch error: {error}"),
            Some(Ok(event)) if relevant(&event, directories) => {
                let deadline = tokio::time::Instant::now() + debounce;
                while tokio::time::timeout_at(deadline, events.recv())
                    .await
                    .is_ok_and(|message| message.is_some())
                {}
                return;
            }
            Some(Ok(_)) => {}
        }
    }
}

/// A watched file changed when an event path sits in a watched directory under a
/// name we were asked to check.
fn relevant(event: &notify::Event, directories: &Targets) -> bool {
    event
        .paths
        .iter()
        .any(|path| match (path.parent(), path.file_name()) {
            (Some(parent), Some(name)) => directories
                .get(parent)
                .is_some_and(|names| names.contains(name)),
            _ => false,
        })
}
