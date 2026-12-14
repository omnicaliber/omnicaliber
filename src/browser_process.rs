//! Native process adapters are unavailable in a browser host.
use crate::cancellation::Cancellation;
use std::{ffi::OsStr, path::Path, time::Duration};
/// Matches the native constant. No program starts here, so no error has it.
pub(crate) const CANNOT_START: &str = "cannot start ";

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
