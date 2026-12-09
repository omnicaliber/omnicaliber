//! Full reruns of observed inputs; no relationship verdict survives a cycle.
use super::{Options, write_account};
use notify::{RecursiveMode, Watcher};
use omnicaliber_core::{
    execution::run_results::RunReport,
    plugins::{Cancellation, Host},
};
use std::{collections::BTreeSet, path::PathBuf, time::Duration};
use tokio::sync::mpsc;

type Events = mpsc::UnboundedReceiver<Result<(), String>>;

pub(super) async fn run(
    options: &Options,
    urls: std::sync::Arc<omnicaliber_core::url_fetch::UrlRetrieval>,
) -> Result<u8, String> {
    let config = options.config.as_ref().ok_or("watch requires --config")?;
    let (sender, mut events) = mpsc::unbounded_channel();
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        if !matches!(&event, Ok(event) if event.kind.is_access()) {
            let _ = sender.send(event.map(|_| ()).map_err(|e| e.to_string()));
        }
    })
    .map_err(|e| e.to_string())?;
    let mut registrations = BTreeSet::new();
    let mut refresh = tokio::time::interval(Duration::from_secs(options.watch_refresh_seconds));
    refresh.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    refresh.tick().await;
    let mut models = Models::default();
    eprintln!(
        "omnicaliber: watching observed inputs; periodic refresh covers unobservable provider changes; Ctrl-C stops"
    );
    loop {
        register(options, None, &mut watcher, &mut registrations)?;
        let discovered = Host::load(&crate::composition::registry()?, config);
        register(
            options,
            discovered.as_ref().ok(),
            &mut watcher,
            &mut registrations,
        )?;
        // Reload manifests after watching their directories: an edit during discovery
        // must not become an unobserved configuration for the first published run.
        let loaded = Host::load(&crate::composition::registry()?, config);
        register(
            options,
            loaded.as_ref().ok(),
            &mut watcher,
            &mut registrations,
        )?;
        let cancel = Cancellation::default();
        let work = async {
            let mut host = loaded?.with_url_retrieval(urls.clone());
            if host.needs_models(&options.files, &options.selected)? {
                host = host.with_models(models.prepare(options)?);
            }
            host.run(&options.files, &options.selected, false, &cancel)
                .await
        };
        match generation(work, &cancel, &mut events).await? {
            Cycle::Changed => continue,
            Cycle::Stopped => {
                write_account(
                    options.accounting_report.as_deref(),
                    models.account.as_ref(),
                )?;
                return Ok(0);
            }
            Cycle::Finished(result) => {
                match result {
                    Ok(report) => emit(options, &report)?,
                    Err(error) => eprintln!("omnicaliber: evaluation failed: {error}"),
                }
                write_account(
                    options.accounting_report.as_deref(),
                    models.account.as_ref(),
                )?;
            }
        }
        tokio::select! {
            signal = tokio::signal::ctrl_c() => { signal.map_err(|e| e.to_string())?; return Ok(0); }
            event = events.recv() => { report_event(event)?; }
            _ = refresh.tick() => {}
        }
    }
}

fn register(
    options: &Options,
    host: Option<&Host>,
    watcher: &mut impl Watcher,
    registrations: &mut BTreeSet<PathBuf>,
) -> Result<(), String> {
    let mut paths = options.files.clone();
    paths.extend(options.config.iter().cloned());
    paths.extend(options.budget.iter().cloned());
    if options.budget.is_some() {
        let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
        paths.extend(crate::resolve_config_path(None, &cwd)?);
        paths.push(cwd.join(".env"));
    }
    if let Some(host) = host {
        paths.extend(host.watch_paths());
    }
    for path in paths {
        let directory = existing_parent(path)?;
        if registrations.insert(directory.clone()) {
            watcher
                .watch(&directory, RecursiveMode::Recursive)
                .map_err(|e| format!("{}: cannot watch: {e}", directory.display()))?;
        }
    }
    Ok(())
}

enum Cycle<T> {
    Changed,
    Stopped,
    Finished(T),
}

async fn generation<T>(
    work: impl Future<Output = T>,
    cancel: &Cancellation,
    events: &mut Events,
) -> Result<Cycle<T>, String> {
    tokio::pin!(work);
    let outcome = tokio::select! {
        biased;
        signal = tokio::signal::ctrl_c() => signal.map(|()| Cycle::Stopped).map_err(|e| e.to_string()),
        event = events.recv() => report_event(event).map(|()| Cycle::Changed),
        report = &mut work => {
            // Synchronous capture may finish after a callback queued a new event.
            if let Ok(event) = events.try_recv() {
                report_event(Some(event))?;
                return Ok(Cycle::Changed);
            }
            return Ok(Cycle::Finished(report));
        }
    };
    cancel.cancel();
    let _ = work.await;
    outcome
}

fn emit(options: &Options, report: &RunReport) -> Result<(), String> {
    let minimum = match options.min_severity.as_str() {
        "warning" => omnicaliber_core::severity::Severity::Warning,
        "error" => omnicaliber_core::severity::Severity::Error,
        _ => omnicaliber_core::severity::Severity::Info,
    };
    let filter = omnicaliber_core::reporting::FindingFilter {
        minimum,
        quiet: options.quiet,
        ..Default::default()
    };
    let mut output = std::io::stdout().lock();
    if options.output_format.is_aggregate() {
        crate::output_format::write_run(options.output_format, &mut output, report, filter)
            .map_err(|e| e.to_string())?;
    } else {
        if options.verbose {
            crate::output_format::write_producers(&mut output, report, filter)
                .map_err(|e| e.to_string())?;
        }
        omnicaliber_core::reporting::write_run(&mut output, report, filter)
            .map_err(|e| e.to_string())?;
    }
    eprintln!(
        "omnicaliber: completed observed-input evaluation (status {}); external effects require refresh",
        report.exit_code()
    );
    Ok(())
}

#[derive(Default)]
struct Models {
    account: Option<omnicaliber_core::accounting::Account>,
    assumptions: Option<String>,
}
impl Models {
    fn prepare(
        &mut self,
        options: &Options,
    ) -> Result<omnicaliber_core::execution::model_calls::ModelService, String> {
        let budget = options
            .budget
            .as_deref()
            .ok_or("selected model checks require --budget")?;
        let source = std::fs::read_to_string(budget).map_err(|e| e.to_string())?;
        if self
            .assumptions
            .as_ref()
            .is_some_and(|previous| previous != &source)
        {
            return Err("watch budget assumptions changed; restart the session to establish a new spending limit".into());
        }
        if self.account.is_none() {
            self.account = Some(omnicaliber_core::accounting::Account::new(
                omnicaliber_core::accounting::Assumptions::parse(&source)?,
                false,
            )?);
            self.assumptions = Some(source);
        }
        let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
        let (config, _) = crate::read_config_from(None, &cwd)?;
        let key = if config.decisions.requires_key() {
            crate::env_api_key("OPENROUTER_API_KEY", false, None)?
        } else {
            String::new()
        };
        if config.decisions.requires_key() && key.is_empty() {
            return Err("host model calls need OPENROUTER_API_KEY".into());
        }
        // Rebuild model settings, retaining spend but no verdict/decision cache.
        let provider = config
            .decisions
            .build(&key)?
            .with_account(self.account.as_ref().ok_or("missing account")?.clone())?;
        omnicaliber_core::execution::model_calls::ModelService::new(provider)
    }
}

fn report_event(event: Option<Result<(), String>>) -> Result<(), String> {
    match event {
        None => Err("watch event stream closed".into()),
        Some(Err(error)) => {
            eprintln!("omnicaliber: watch error; forcing full refresh: {error}");
            Ok(())
        }
        Some(Ok(())) => Ok(()),
    }
}

fn existing_parent(path: PathBuf) -> Result<PathBuf, String> {
    let absolute = std::env::current_dir()
        .map_err(|e| e.to_string())?
        .join(path);
    let mut directory = if absolute.is_dir() {
        absolute.as_path()
    } else {
        absolute.parent().ok_or("watch path has no parent")?
    };
    while !directory.is_dir() {
        directory = directory
            .parent()
            .ok_or("watch path has no existing ancestor")?;
    }
    std::fs::canonicalize(directory).map_err(|e| e.to_string())
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "test fixtures")]
mod tests {
    use super::*;
    #[tokio::test]
    async fn ready_change_wins_over_ready_result_and_drains_cancelled_work() {
        let (sender, mut events) = mpsc::unbounded_channel();
        sender.send(Ok(())).expect("event");
        let cancel = Cancellation::default();
        let result = generation(async { 42 }, &cancel, &mut events)
            .await
            .expect("cycle");
        assert!(matches!(result, Cycle::Changed));
        assert!(cancel.cancelled());
    }
    #[tokio::test]
    async fn event_queued_during_capture_discards_the_completed_result() {
        let (sender, mut events) = mpsc::unbounded_channel();
        let cancel = Cancellation::default();
        let work = async {
            sender.send(Ok(())).expect("event");
            42
        };
        let result = generation(work, &cancel, &mut events).await.expect("cycle");
        assert!(matches!(result, Cycle::Changed));
    }
    #[tokio::test]
    async fn unknown_watcher_error_forces_refresh_and_waits_for_cleanup() {
        let (sender, mut events) = mpsc::unbounded_channel();
        sender
            .send(Err("unknown event scope".into()))
            .expect("event");
        let cancel = Cancellation::default();
        let cleaned = std::sync::atomic::AtomicBool::new(false);
        let work = async {
            cancel.wait().await;
            cleaned.store(true, std::sync::atomic::Ordering::SeqCst);
        };
        let result = generation(work, &cancel, &mut events).await.expect("cycle");
        assert!(matches!(result, Cycle::Changed));
        assert!(cleaned.load(std::sync::atomic::Ordering::SeqCst));
    }
    #[tokio::test]
    async fn quiet_generation_publishes_without_cancelling() {
        let (_sender, mut events) = mpsc::unbounded_channel();
        let cancel = Cancellation::default();
        assert!(matches!(
            generation(async { 42 }, &cancel, &mut events)
                .await
                .expect("cycle"),
            Cycle::Finished(42)
        ));
        assert!(!cancel.cancelled());
    }
}
