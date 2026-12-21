//! Sends requests to plugin processes and checks what comes back.
use super::{
    Cancellation, Host, Worker, blocked,
    dependencies::fingerprint,
    pool::Lease,
    protocol,
    requests::{self, ExportRequest, HostRequest},
};
use crate::{
    adapter_process::{Limits, Session, serialize_request},
    execution::model_calls::Decisions,
    extractors::ConfiguredPrograms,
    rule_services::{RuleService, RuleServices},
};
use serde_json::{Value, json};
use std::num::NonZeroU64;

/// Bounds requests and answers that carry facts.
const FACT_BYTES: usize = 8 * 1024 * 1024;

/// Bounds every other answer, so a worker that never ends its line can't use up
/// the host's memory. An adapter returns a whole document's text in one.
const ANSWER_BYTES: usize = 256 * 1024 * 1024;

/// Why an exchange stopped before its last answer.
enum Stop {
    /// The process had answered other requests, and failed at the start of this
    /// one. It may have been about to end, or have written the end of an earlier
    /// rule's output, so a new one gets a try.
    Retry,
    /// The next unanswered export failed. Later ones can still run.
    Export(String),
    /// No export can run.
    All(String),
}

impl Host {
    /// Send one request and return its result.
    pub(super) async fn call<Request: ExportRequest>(
        &self,
        worker: &Worker,
        mut request: Request,
        cancellation: &Cancellation,
        artifact: Option<&str>,
    ) -> Result<Value, String> {
        // Stamp the negotiated protocol the host accepted for this worker, so the
        // version on the wire is the one load-time negotiation validated, not a
        // literal repeated at each call site.
        requests::stamp(&mut request, worker.manifest.protocol)?;
        let export = request.export().to_owned();
        let semantic = Request::DECIDES
            && worker
                .manifest
                .rules
                .get(&export)
                .map(|rule| RuleServices::of_worker(&rule.services))
                .transpose()?
                .is_some_and(|services| services.contains(RuleService::DecisionModel));
        let decisions = semantic
            .then(|| {
                let artifact = artifact.ok_or("semantic check missing target attribution")?;
                let request = serde_json::to_value(&request).map_err(|e| e.to_string())?;
                self.decisions_for(worker, &request, artifact)
            })
            .transpose()?;
        let limits = Limits {
            timeout: worker.timeout,
            bytes: if Request::FACTS {
                FACT_BYTES
            } else {
                ANSWER_BYTES
            },
            callbacks: semantic,
        };
        let sends = if Request::SENDS_FACTS {
            FACT_BYTES
        } else {
            usize::MAX
        };
        // A request holds its whole payload's fields, which makes a large future.
        Box::pin(self.exchange(
            worker,
            request,
            &[&export],
            (limits, sends),
            decisions.as_ref(),
            cancellation,
        ))
        .await
        .pop()
        .ok_or("missing answer")?
    }

    /// Send one document with the rules to run on it. Return one result for each
    /// rule, in order.
    pub(super) async fn call_checks(
        &self,
        worker: &Worker,
        mut request: protocol::CheckRequest,
        cancellation: &Cancellation,
    ) -> Vec<Result<Value, String>> {
        request.cache_enabled = self.cache.as_ref().map(|_| true);
        let exports: Vec<_> = request
            .checks
            .iter()
            .map(|check| check.export.clone())
            .collect();
        let exports: Vec<_> = exports.iter().map(String::as_str).collect();
        if let Err(error) = requests::stamp(&mut request, worker.manifest.protocol) {
            return vec![Err(error); exports.len()];
        }
        let limits = Limits {
            timeout: worker.timeout,
            bytes: ANSWER_BYTES,
            callbacks: true,
        };
        let limits = (limits, usize::MAX);
        Box::pin(self.exchange(worker, request, &exports, limits, None, cancellation)).await
    }

    /// Collect one answer for each export. A process that stops fails only the
    /// export that it was working on, and a new process gets the rest. `limits` bound
    /// each answer, and then the size of the request.
    async fn exchange(
        &self,
        worker: &Worker,
        mut request: impl HostRequest,
        exports: &[&str],
        limits: (Limits, usize),
        decisions: Option<&Decisions>,
        cancellation: &Cancellation,
    ) -> Vec<Result<Value, String>> {
        if worker.manifest.component_digest.is_some() {
            request.number(NonZeroU64::MIN);
            let message = serde_json::to_value(&request).map_err(|e| e.to_string());
            let mut answers = Vec::new();
            for export in exports {
                let answer = self.component_call(worker, &message, export).await;
                answers.push(answer);
            }
            return answers;
        }
        let mut answers = Vec::with_capacity(exports.len());
        let mut fresh = false;
        while answers.len() < exports.len() {
            let answered = answers.len();
            let attempt = self.attempt(
                worker,
                &mut request,
                &exports[answered..],
                limits,
                decisions,
                fresh,
                &mut answers,
                cancellation,
            );
            let stop = tokio::select! {
                attempt = attempt => attempt.err(),
                () = cancellation.wait() => Some(Stop::All("cancelled".into())),
            };
            fresh = false;
            match stop {
                None => {}
                Some(Stop::Retry) => fresh = true,
                Some(Stop::Export(error)) => answers.push(Err(error)),
                Some(Stop::All(error)) => answers.resize(exports.len(), Err(error)),
            }
            request.answered(answers.len() - answered);
        }
        answers
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "one exchange's request, limits, and results stay explicit"
    )]
    async fn attempt(
        &self,
        worker: &Worker,
        request: &mut impl HostRequest,
        exports: &[&str],
        (limits, sends): (Limits, usize),
        decisions: Option<&Decisions>,
        fresh: bool,
        answers: &mut Vec<Result<Value, String>>,
        cancellation: &Cancellation,
    ) -> Result<(), Stop> {
        let mut lease = self
            .process(worker, fresh, cancellation)
            .await
            .map_err(Stop::All)?;
        let process = lease.process().map_err(Stop::All)?;
        let session = &mut process.session;
        let reused = session.requests() > 0;
        let number = session.requests() + 1;
        request.number(NonZeroU64::new(number).unwrap_or(requests::UNNUMBERED));
        let encoding = worker.manifest.encoding.unwrap_or_default();
        let message = serialize_request(encoding, request).map_err(Stop::All)?;
        if message.len() > sends {
            return Err(Stop::All("the request's facts exceed 8 MiB".into()));
        }
        session.request(message);
        let partition = if limits.callbacks && decisions.is_none() {
            self.partition(worker)
        } else {
            None
        };
        for (index, export) in exports.iter().enumerate() {
            let answer = session
                .answer(limits, |message| async {
                    match decisions {
                        Some(decisions) => decisions.answer(message).await,
                        None if message["operation"] == "cache@1" => {
                            let cache = partition.clone();
                            tokio::task::spawn_blocking(move || {
                                super::cache::answer(cache.as_ref(), message)
                            })
                            .await
                            .map_err(|e| e.to_string())
                        }
                        None => Err("the rule declares no services".into()),
                    }
                })
                .await
                .map_err(|stopped| {
                    if reused && index == 0 && stopped.retry {
                        Stop::Retry
                    } else {
                        Stop::Export(stopped.message)
                    }
                })?;
            let answer = result(worker, number, export, answer).map_err(|error| {
                if reused && index == 0 && !session.asked() {
                    Stop::Retry
                } else {
                    Stop::Export(error)
                }
            })?;
            answers.push(answer);
        }
        if let Err(stopped) = session.settled() {
            answers.pop();
            return Err(Stop::Export(stopped.message));
        }
        // An unreadable dependency leaves no revision to compare on reuse.
        if process.revision.is_some() {
            lease.finish();
        }
        Ok(())
    }

    /// A process that runs the plugin's current files.
    async fn process(
        &self,
        worker: &Worker,
        fresh: bool,
        cancellation: &Cancellation,
    ) -> Result<Lease<'_>, String> {
        // Every plugin process starts below, so this covers each kind of call.
        if let ConfiguredPrograms::Blocked { hint } = self.programs {
            return Err(blocked(&worker.manifest.id, hint));
        }
        if cancellation.cancelled() {
            return Err("cancelled".into());
        }
        let (executable, arguments) = worker.command()?;
        // Each rule checks its own dependencies separately.
        let revision = worker
            .implementation_files()
            .and_then(|files| fingerprint(&files, &self.root, cancellation, &self.digests))
            .ok();
        let name = &worker.manifest.id;
        self.pool
            .lease(name, revision.as_ref(), fresh, || {
                let encoding = worker.manifest.encoding.unwrap_or_default();
                Session::start(&executable, &arguments, name, encoding)
            })
            .await
    }
}

/// The outer error means that the process can't be trusted any more. The inner
/// one is the export's own failure.
pub(super) fn result(
    worker: &Worker,
    request: u64,
    export: &str,
    mut answer: Value,
) -> Result<Result<Value, String>, String> {
    let manifest = &worker.manifest;
    if answer.get("protocol") != Some(&json!(manifest.protocol))
        || answer.get("id") != Some(&json!(manifest.id))
        || answer.get("version") != Some(&json!(manifest.version))
    {
        return Err(format!(
            "{}: response protocol/identity/version mismatch; expected protocol {}, version {}",
            manifest.id, manifest.protocol, manifest.version
        ));
    }
    if answer.get("request") != Some(&json!(request))
        || answer.get("export") != Some(&json!(export))
    {
        return Err(format!(
            "{}: expected the response to request {request} for {export}, but got request {} for {}",
            manifest.id,
            answer.get("request").unwrap_or(&Value::Null),
            answer.get("export").unwrap_or(&Value::Null),
        ));
    }
    if let Some(error) = answer.get("error") {
        return Ok(Err(format!("{}: {error}", manifest.id)));
    }
    Ok(answer
        .get_mut("result")
        .map(Value::take)
        .ok_or_else(|| format!("{}: missing result", manifest.id)))
}
