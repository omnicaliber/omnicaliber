//! Keeps plugin processes running between requests (ADR 0062).
//!
//! A process serves one request at a time. Its caller owns it meanwhile, so a
//! caller that stops early drops the process, which kills it.
use crate::adapter_process::Session;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};
use tokio::sync::Notify;

/// How long a request waits for a running process before it starts another.
/// Quick rules then share a few processes, and slow ones still get one for each
/// file that's checked at once. It's close to an interpreter's startup time, so
/// waiting costs about as much as starting.
const START_ANOTHER_AFTER: Duration = Duration::from_millis(50);
/// How long processes may take to exit after their input ends.
const EXIT_GRACE: Duration = Duration::from_millis(500);

/// The idle processes of every plugin.
#[derive(Default)]
pub(super) struct Pool {
    state: Mutex<State>,
    returned: Notify,
}

#[derive(Default)]
struct State {
    /// Counts [`Pool::retire`] calls, so a process that was busy during one
    /// isn't reused either.
    generation: u64,
    plugins: BTreeMap<String, Processes>,
}

#[derive(Default)]
struct Processes {
    idle: Vec<Process>,
    /// Processes of this generation, idle or serving a request.
    running: usize,
}

/// A process and what it was started from.
pub(super) struct Process {
    pub(super) session: Session,
    /// The plugin's files when the process started. It doesn't see later edits.
    pub(super) revision: Option<String>,
}

/// A process that serves one caller. Dropping it without [`Lease::finish`] kills
/// the process.
pub(super) struct Lease<'a> {
    pool: &'a Pool,
    plugin: String,
    generation: u64,
    /// Whether the pool counts this process as running on the lease's behalf.
    counted: bool,
    process: Option<Process>,
}

impl super::Host {
    pub(crate) fn validate_workers(&self, ids: &BTreeSet<String>) -> Result<(), String> {
        for id in ids {
            if self
                .plugins
                .workers
                .get(id)
                .is_none_or(|worker| worker.manifest.command.is_empty())
            {
                return Err(format!(
                    "reuse_workers: {id:?} must name a configured process plugin"
                ));
            }
        }
        Ok(())
    }

    pub(crate) fn case_host(&self, share: bool) -> Result<Self, String> {
        let mut host = Self::new(self.config.clone(), self.programs)?;
        if share {
            host.pool = std::sync::Arc::clone(&self.pool);
        }
        Ok(host)
    }

    pub(crate) fn finish_case(&self, ids: &BTreeSet<String>) {
        self.pool.retain(ids);
    }
}

impl Pool {
    fn state(&self) -> MutexGuard<'_, State> {
        // Each change leaves the counts right, so a panic elsewhere breaks nothing.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Lend an idle process that started from `revision`, or start one. `fresh`
    /// never lends one that has served another request.
    pub(super) async fn lease(
        &self,
        plugin: &str,
        revision: Option<&String>,
        fresh: bool,
        start: impl FnOnce() -> Result<Session, String>,
    ) -> Result<Lease<'_>, String> {
        let wait = tokio::time::sleep(START_ANOTHER_AFTER);
        tokio::pin!(wait);
        loop {
            // Register before looking, so that a return in between isn't missed.
            let returned = self.returned.notified();
            tokio::pin!(returned);
            returned.as_mut().enable();
            if fresh {
                break;
            }
            if let Some(lease) = self.idle(plugin, revision) {
                return Ok(lease);
            }
            if self.running(plugin) == 0 {
                break;
            }
            tokio::select! {
                () = returned => {}
                () = &mut wait => break,
            }
        }
        // Count the process before it starts, so callers that arrive together
        // wait for the first one.
        let mut lease = self.reserve(plugin);
        lease.process = Some(Process {
            session: start()?,
            revision: revision.cloned(),
        });
        Ok(lease)
    }

    fn running(&self, plugin: &str) -> usize {
        self.state()
            .plugins
            .get(plugin)
            .map_or(0, |processes| processes.running)
    }

    fn reserve(&self, plugin: &str) -> Lease<'_> {
        let mut state = self.state();
        state.plugins.entry(plugin.into()).or_default().running += 1;
        Lease {
            pool: self,
            plugin: plugin.into(),
            generation: state.generation,
            counted: true,
            process: None,
        }
    }

    fn idle(&self, plugin: &str, revision: Option<&String>) -> Option<Lease<'_>> {
        let mut outdated = Vec::new();
        let mut state = self.state();
        let generation = state.generation;
        let processes = state.plugins.get_mut(plugin)?;
        let found = loop {
            let Some(mut process) = processes.idle.pop() else {
                break None;
            };
            if process.revision.as_ref() == revision && process.session.running() {
                break Some(process);
            }
            processes.running -= 1;
            outdated.push(process);
        };
        drop(state);
        close(outdated);
        found.map(|process| Lease {
            pool: self,
            plugin: plugin.into(),
            generation,
            counted: true,
            process: Some(process),
        })
    }

    /// Stop reusing every process, because the files that it may have read can
    /// have changed.
    pub(super) fn retire(&self) {
        self.retain(&BTreeSet::new());
    }

    fn retain(&self, ids: &BTreeSet<String>) {
        let mut state = self.state();
        state.generation += 1;
        // Outstanding leases belong to the old generation. Only idle processes
        // can carry over, so count those alone in the new generation.
        let mut retired = Vec::new();
        state.plugins.retain(|id, processes| {
            if ids.contains(id) {
                processes.running = processes.idle.len();
                true
            } else {
                retired.append(&mut processes.idle);
                false
            }
        });
        drop(state);
        close(retired);
        self.returned.notify_waiters();
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        self.retire();
    }
}

impl Lease<'_> {
    /// The leased process.
    pub(super) fn process(&mut self) -> Result<&mut Process, String> {
        self.process
            .as_mut()
            .ok_or_else(|| "missing process".into())
    }

    /// Return a process that answered everything it was asked.
    pub(super) fn finish(mut self) {
        let mut state = self.pool.state();
        if state.generation == self.generation
            && let Some(processes) = state.plugins.get_mut(&self.plugin)
        {
            processes.idle.extend(self.process.take());
            self.counted = false;
        }
        drop(state);
        self.pool.returned.notify_waiters();
        close(self.process.take());
    }
}

impl Drop for Lease<'_> {
    fn drop(&mut self) {
        let mut state = self.pool.state();
        if self.counted
            && state.generation == self.generation
            && let Some(processes) = state.plugins.get_mut(&self.plugin)
        {
            processes.running -= 1;
            drop(state);
            self.pool.returned.notify_waiters();
        }
    }
}

/// End the processes' input and let them exit by themselves, so that they can
/// flush what they hold and keep what they started. Kill those that don't.
fn close(processes: impl IntoIterator<Item = Process>) {
    let mut processes: Vec<_> = processes.into_iter().collect();
    for process in &mut processes {
        process.session.close();
    }
    let deadline = Instant::now() + EXIT_GRACE;
    while !processes.is_empty() && Instant::now() < deadline {
        processes.retain_mut(|process| process.session.running());
        if !processes.is_empty() {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    #![allow(clippy::unwrap_used, reason = "test fixtures")]
    use super::*;
    use crate::config::plugins::Encoding;
    use std::path::Path;

    fn start() -> Result<Session, String> {
        Session::start(Path::new("/bin/cat"), &[], "fixture", Encoding::Json)
    }

    fn id(lease: &mut Lease<'_>) -> u32 {
        lease.process().unwrap().session.id()
    }

    #[tokio::test]
    async fn a_finished_process_serves_the_next_request() {
        let pool = Pool::default();
        let mut first = pool.lease("p", None, false, start).await.unwrap();
        let process = id(&mut first);
        first.finish();
        let mut second = pool.lease("p", None, false, start).await.unwrap();
        assert_eq!(id(&mut second), process);
        // A caller that gives up doesn't return its process.
        drop(second);
        let mut third = pool.lease("p", None, false, start).await.unwrap();
        assert_ne!(id(&mut third), process);
        assert_eq!(pool.running("p"), 1);
    }

    #[tokio::test]
    async fn a_request_waits_for_a_process_before_starting_another() {
        let pool = Pool::default();
        let mut first = pool.lease("p", None, false, start).await.unwrap();
        let process = id(&mut first);
        let (mut second, ()) = tokio::join!(
            async { pool.lease("p", None, false, start).await.unwrap() },
            async { first.finish() },
        );
        assert_eq!(id(&mut second), process);
        // The process is busy for longer than a request waits.
        let mut third = pool.lease("p", None, false, start).await.unwrap();
        assert_ne!(id(&mut third), process);
        assert_eq!(pool.running("p"), 2);
    }

    #[tokio::test]
    async fn changed_and_retired_processes_are_replaced() {
        let pool = Pool::default();
        let (old, new) = ("old".to_owned(), "new".to_owned());
        let mut first = pool.lease("p", Some(&old), false, start).await.unwrap();
        let process = id(&mut first);
        first.finish();
        let mut second = pool.lease("p", Some(&new), false, start).await.unwrap();
        assert_ne!(id(&mut second), process);
        let process = id(&mut second);
        pool.retire();
        second.finish();
        let mut third = pool.lease("p", Some(&new), false, start).await.unwrap();
        assert_ne!(id(&mut third), process);
        assert_eq!(pool.running("p"), 1);
    }

    #[tokio::test]
    async fn processes_exit_by_themselves_when_the_pool_closes() {
        let directory = tempfile::tempdir().unwrap();
        let marker = directory.path().join("flushed");
        let script = format!("cat >/dev/null; echo done > {}", marker.display());
        let pool = Pool::default();
        let start = || {
            Session::start(
                Path::new("/bin/sh"),
                &["-c".into(), script],
                "fixture",
                Encoding::Json,
            )
        };
        pool.lease("p", None, false, start).await.unwrap().finish();
        drop(pool);
        assert_eq!(std::fs::read_to_string(marker).unwrap(), "done\n");
    }
}
