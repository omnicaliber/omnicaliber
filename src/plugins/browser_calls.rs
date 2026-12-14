//! A browser host has no processes, so every plugin call fails.
use super::{Cancellation, Host, Worker, protocol, requests};
use serde_json::Value;

const UNAVAILABLE: &str = "worker plugins are unavailable in the browser";

#[allow(
    clippy::unused_self,
    clippy::unused_async,
    clippy::unused_async_trait_impl,
    reason = "the signatures match the native ones"
)]
impl Host {
    pub(super) async fn call(
        &self,
        _worker: &Worker,
        _request: impl requests::ExportRequest,
        _cancellation: &Cancellation,
        _artifact: Option<&str>,
    ) -> Result<Value, String> {
        Err(UNAVAILABLE.into())
    }

    pub(super) async fn call_checks(
        &self,
        _worker: &Worker,
        request: protocol::CheckRequest,
        _cancellation: &Cancellation,
    ) -> Vec<Result<Value, String>> {
        vec![Err(UNAVAILABLE.into()); request.checks.len()]
    }
}
