//! Native process adapters are unavailable in a browser host.
#[path = "adapter_process/json.rs"]
mod json;
use crate::cancellation::Cancellation;
pub(crate) use json::UniqueValue;
use std::{ffi::OsStr, path::Path, time::Duration};
/// Matches the native constant. No program starts here, so no error has it.
pub(crate) const CANNOT_START: &str = "cannot start ";

pub(crate) fn serialize_request(_request: &serde_json::Value) -> Result<Vec<u8>, String> {
    Err("worker plugins are unavailable in the browser".into())
}

pub(crate) fn run<S: AsRef<OsStr> + Sync>(
    _executable: &Path,
    _args: &[S],
    _input: Option<&[u8]>,
    _name: &str,
    _timeout: Duration,
    _cancel: Option<&Cancellation>,
) -> Result<String, String> {
    Err("process adapters are unavailable in the browser".into())
}
#[allow(clippy::unused_async)] // Keep the native and browser adapter signatures identical.
pub(crate) async fn run_async<S: AsRef<OsStr>>(
    _executable: &Path,
    _args: &[S],
    _input: Option<&[u8]>,
    _name: &str,
    _timeout: Duration,
    _limit: Option<u64>,
) -> Result<String, String> {
    Err("worker plugins are unavailable in the browser".into())
}

#[allow(clippy::unused_async)] // Match the native process boundary without dispatching callbacks.
pub(crate) async fn converse<F, Fut>(
    _executable: &Path,
    _args: &[String],
    _request: &serde_json::Value,
    _timeout: Duration,
    _callback: F,
) -> Result<String, String>
where
    F: FnMut(serde_json::Value) -> Fut,
    Fut: std::future::Future<Output = Result<serde_json::Value, String>>,
{
    Err("worker plugins are unavailable in the browser".into())
}
