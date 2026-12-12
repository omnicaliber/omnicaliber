//! Requests being answered, and what stops them. A plugin rule can run for
//! seconds, so an edit or a cancelled request stops the work it makes useless.
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use lsp_server::{ErrorCode, RequestId, Response, ResponseError};
use lsp_types::{DiagnosticServerCancellationData, Uri};
use omnicaliber_core::cancellation::Cancellation;

/// Why a request stopped before its answer was ready.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stop {
    /// The document changed, so the answer would describe old text.
    Edited,
    /// The client cancelled the request, or is shutting the server down.
    Cancelled,
}

/// One request being answered.
pub(super) struct Job {
    uri: Uri,
    /// Whether the request pulls diagnostics, which a client can be told to
    /// pull again.
    diagnostics: bool,
    stopped: OnceLock<Stop>,
    pub(super) cancel: Cancellation,
}

impl Job {
    fn stop(&self, reason: Stop) {
        // The first reason decides the response.
        let _ = self.stopped.set(reason);
        self.cancel.cancel();
    }

    /// The error to send in place of `response` when the request was stopped.
    pub(super) fn conclude(&self, response: Response) -> Response {
        let Some(reason) = self.stopped.get() else {
            return response;
        };
        let (code, message, data) = match reason {
            Stop::Cancelled => (
                ErrorCode::RequestCanceled,
                "the request was cancelled",
                None,
            ),
            Stop::Edited if self.diagnostics => (
                ErrorCode::ServerCancelled,
                "the document changed",
                serde_json::to_value(DiagnosticServerCancellationData {
                    retrigger_request: true,
                })
                .ok(),
            ),
            Stop::Edited => (ErrorCode::ContentModified, "the document changed", None),
        };
        Response {
            id: response.id,
            response_result: Err(ResponseError {
                code: code as i32,
                message: message.to_owned(),
                data,
            }),
        }
    }
}

/// The requests being answered, by identifier.
#[derive(Default)]
pub(super) struct Running(Mutex<HashMap<RequestId, Arc<Job>>>);

impl Running {
    fn jobs(&self) -> MutexGuard<'_, HashMap<RequestId, Arc<Job>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn start(&self, id: RequestId, uri: Uri, diagnostics: bool) -> Arc<Job> {
        let job = Arc::new(Job {
            uri,
            diagnostics,
            stopped: OnceLock::new(),
            cancel: Cancellation::default(),
        });
        self.jobs().insert(id, Arc::clone(&job));
        job
    }

    pub(super) fn finish(&self, id: &RequestId) {
        self.jobs().remove(id);
    }

    pub(super) fn cancel(&self, id: &RequestId) {
        if let Some(job) = self.jobs().get(id) {
            job.stop(Stop::Cancelled);
        }
    }

    /// Stop the requests about a document that changed.
    pub(super) fn edited(&self, uri: &Uri) {
        for job in self.jobs().values().filter(|job| job.uri == *uri) {
            job.stop(Stop::Edited);
        }
    }

    pub(super) fn cancel_all(&self) {
        for job in self.jobs().values() {
            job.stop(Stop::Cancelled);
        }
    }
}
