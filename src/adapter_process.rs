//! Owner: OCR/audio adapter maintainers. Keep process creation and lifecycle tests
//! here so every adapter bounds pipe I/O as well as child execution.
mod encoding;
mod json;
#[cfg(debug_assertions)]
mod request_validation;
mod session;

use crate::{cancellation::Cancellation, config::plugins::Encoding, process_groups::Program};
pub(crate) use json::UniqueValue;
pub(crate) use session::{Limits, Session};
use std::{ffi::OsStr, path::Path, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::Command,
};

/// Begins the error for a program that the system couldn't launch.
pub(crate) const CANNOT_START: &str = "cannot start ";

pub(crate) fn serialize_request(
    encoding: Encoding,
    request: &impl serde::Serialize,
) -> Result<Vec<u8>, String> {
    #[cfg(debug_assertions)]
    request_validation::validate(
        &serde_json::to_value(request).map_err(|error| error.to_string())?,
    )?;
    encoding::encode(encoding, request)
}

/// Run a subprocess adapter to completion, or until `cancel` is raised.
///
/// `cancel` is `None` for one-shot callers, whose behavior is exactly a bounded
/// `capture_async`. When a host supplies a token (a watch cycle), raising it drops
/// the `capture_async` future. Dropping a [`Program`] kills it, so the subprocess doesn't
/// run out its deadline against stale input.
pub(crate) fn run<S: AsRef<OsStr> + Sync>(
    executable: &Path,
    args: &[S],
    input: Option<&[u8]>,
    name: &str,
    timeout: Duration,
    cancel: Option<&Cancellation>,
) -> Result<String, String> {
    run_with_diagnostics(executable, args, input, name, timeout, cancel).map(|output| output.stdout)
}

/// Completed process output, preserving warnings emitted on successful exits.
pub(crate) struct ProcessOutput {
    pub(crate) stdout: String,
    pub(crate) stderr: String,
}

pub(crate) fn run_with_diagnostics<S: AsRef<OsStr> + Sync>(
    executable: &Path,
    args: &[S],
    input: Option<&[u8]>,
    name: &str,
    timeout: Duration,
    cancel: Option<&Cancellation>,
) -> Result<ProcessOutput, String> {
    run_bounded_diagnostics(executable, args, input, name, timeout, cancel, None)
}

#[allow(clippy::too_many_arguments, reason = "bounded process invocation")]
pub(crate) fn run_bounded_diagnostics<S: AsRef<OsStr> + Sync>(
    executable: &Path,
    args: &[S],
    input: Option<&[u8]>,
    name: &str,
    timeout: Duration,
    cancel: Option<&Cancellation>,
    limit: Option<u64>,
) -> Result<ProcessOutput, String> {
    // A superseded cycle drains its remaining inputs; an extraction that has not
    // started must not spawn a subprocess (and bill a paid OCR command adapter) once
    // cancelled, so short-circuit before the child exists rather than kill it after.
    if cancel.is_some_and(Cancellation::cancelled) {
        return Err(format!("{name} cancelled"));
    }
    // A private runtime thread also supports synchronous adapters called from
    // inside a host's Tokio runtime, without nested block_on or blocking I/O tasks.
    std::thread::scope(|scope| {
        scope
            .spawn(|| {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map_err(|e| format!("cannot start {name} runtime: {e}"))?;
                runtime.block_on(async {
                    let work = capture_async(executable, args, input, name, timeout, limit);
                    match cancel {
                        None => work.await,
                        Some(cancel) => tokio::select! {
                            result = work => result,
                            () = cancel.wait() => Err(format!("{name} cancelled")),
                        },
                    }
                })
            })
            .join()
            .map_err(|_| format!("{name} process worker panicked"))?
    })
}

async fn read_pipe(
    reader: impl tokio::io::AsyncRead + Unpin,
    output: &mut Vec<u8>,
    limit: Option<u64>,
) -> std::io::Result<usize> {
    let read = reader
        .take(limit.map_or(u64::MAX, |limit| limit + 1))
        .read_to_end(output)
        .await?;
    if limit.is_some_and(|limit| read as u64 > limit) {
        return Err(std::io::Error::other("worker output exceeds byte limit"));
    }
    Ok(read)
}

pub(crate) async fn capture_async<S: AsRef<OsStr>>(
    executable: &Path,
    args: &[S],
    input: Option<&[u8]>,
    name: &str,
    timeout: Duration,
    limit: Option<u64>,
) -> Result<ProcessOutput, String> {
    if timeout.is_zero() {
        return Err(format!("{name} timed out after {timeout:?}"));
    }
    let deadline = tokio::time::Instant::now()
        .checked_add(timeout)
        .ok_or_else(|| format!("{name} timeout is too large"))?;
    let mut program = Program::spawn(
        Command::new(executable)
            .args(args)
            .stdin(if input.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped()),
    )
    .map_err(|e| format!("{CANNOT_START}{name} ({}): {e}", executable.display()))?;
    let stdin = program.child.stdin.take();
    let stdout = program.child.stdout.take();
    let stderr = program.child.stderr.take();
    let mut output = Vec::new();
    let mut diagnostics = Vec::new();
    // The futures own the pipes: cancellation closes them even if a descendant
    // inherited a handle. No blocking reader/writer threads remain to join.
    let completion = tokio::time::timeout_at(deadline, async {
        let (written, _, _) = tokio::try_join!(
            async move {
                let result = async move {
                    if let Some(mut stdin) = stdin {
                        stdin.write_all(input.unwrap_or_default()).await?;
                    }
                    Ok::<_, std::io::Error>(())
                }
                .await;
                // Input rejection must not discard the child's stderr or exit status.
                Ok::<_, std::io::Error>(result)
            },
            async {
                read_pipe(
                    stdout.ok_or_else(|| std::io::Error::other("missing stdout"))?,
                    &mut output,
                    limit,
                )
                .await
            },
            async {
                read_pipe(
                    stderr.ok_or_else(|| std::io::Error::other("missing stderr"))?,
                    &mut diagnostics,
                    limit,
                )
                .await
            },
        )?;
        Ok::<_, std::io::Error>((program.wait().await?, written))
    })
    .await;
    let detail = String::from_utf8_lossy(&diagnostics);
    let (status, written) = match completion {
        Ok(Ok((status, written))) => (status, written),
        Ok(Err(error)) => {
            let cleanup = program.kill().await;
            return Err(format!(
                "{name} pipe I/O failed: {error}; {}; cleanup: {cleanup:?}",
                detail.trim()
            ));
        }
        Err(_) => {
            program.kill().await.map_err(|e| {
                format!(
                    "{name} timed out; cannot terminate/reap child: {e}; {}",
                    detail.trim()
                )
            })?;
            return Err(format!(
                "{name} timed out after {timeout:?}: {}",
                detail.trim()
            ));
        }
    };
    if !status.success() {
        return Err(format!("{name} failed ({status}): {}", detail.trim()));
    }
    written.map_err(|e| format!("{name} input failed: {e}; {}", detail.trim()))?;
    Ok(ProcessOutput {
        stdout: String::from_utf8(output)
            .map_err(|e| format!("{name} output is not UTF-8: {e}"))?,
        stderr: detail.into_owned(),
    })
}

#[cfg(all(test, unix))]
mod tests {
    #![allow(clippy::unwrap_used, reason = "test fixtures")]
    use super::*;
    use std::time::Instant;

    #[test]
    fn drains_both_outputs_while_writing_large_input() {
        let input = vec![b'x'; 1024 * 1024];
        let output = run(Path::new("/bin/sh"), &[
            "-c", "dd if=/dev/zero bs=65536 count=16 2>/dev/null; dd if=/dev/zero bs=65536 count=16 1>&2 2>/dev/null; cat",
        ], Some(&input), "fixture", Duration::from_secs(10), None).unwrap();
        assert_eq!(output.len(), 2 * 1024 * 1024);
        assert_eq!(&output.as_bytes()[1024 * 1024..], input);
    }

    #[test]
    fn blocked_stdin_times_out_with_diagnostics_and_reaps_child() {
        let started = Instant::now();
        let error = run(
            Path::new("/bin/sh"),
            &["-c", "echo $$ >&2; echo stalled >&2; while :; do :; done"],
            Some(&vec![0; 1024 * 1024]),
            "fixture",
            Duration::from_millis(200),
            None,
        )
        .unwrap_err();
        assert!(started.elapsed() < Duration::from_secs(5));
        assert!(error.contains("timed out"), "{error}");
        assert!(error.contains("stalled"), "{error}");
        let pid = error.split(": ").nth(1).unwrap().lines().next().unwrap();
        let alive = std::process::Command::new("/bin/kill")
            .args(["-0", pid])
            .output()
            .unwrap()
            .status
            .success();
        assert!(!alive, "child {pid} is still alive or unreaped");
    }

    #[test]
    fn descendant_holding_pipes_does_not_hold_reader_open() {
        let started = Instant::now();
        let error = run(
            Path::new("/bin/sh"),
            &["-c", "sleep 2 & exit 0"],
            None,
            "fixture",
            Duration::from_millis(100),
            None,
        )
        .unwrap_err();
        assert!(error.contains("timed out"), "{error}");
        assert!(started.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn cancellation_returns_promptly_instead_of_waiting_out_the_deadline() {
        let cancel = Cancellation::default();
        let signal = cancel.clone();
        // Raise the signal once the child is surely running.
        let canceller = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            signal.cancel();
        });
        let started = Instant::now();
        // A spinning child under a long deadline: cancelling must abandon it rather
        // than wait the deadline out. The kill itself is the kill_on_drop path the
        // timeout tests above cover, reached here by dropping the work future.
        let error = run(
            Path::new("/bin/sh"),
            &["-c", "while :; do :; done"],
            None,
            "fixture",
            Duration::from_secs(30),
            Some(&cancel),
        )
        .unwrap_err();
        canceller.join().unwrap();
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "cancel waited out the deadline"
        );
        assert!(error.contains("cancelled"), "{error}");
    }

    /// Wait for a process to disappear; init reaps an orphan some time after it dies.
    fn gone(pid: &str) -> bool {
        (0..200).any(|_| {
            let alive = std::process::Command::new("/bin/kill")
                .args(["-0", pid])
                .stderr(Stdio::null())
                .status()
                .unwrap()
                .success();
            if alive {
                std::thread::sleep(Duration::from_millis(25));
            }
            !alive
        })
    }

    #[test]
    fn stopping_a_contained_program_stops_its_descendants() {
        crate::process_groups::contain();
        let directory = tempfile::tempdir().unwrap();
        for (case, script, timeout, cancelled) in [
            ("cancelled", "wait", 60, true),
            ("timed-out", "wait", 2, false),
            // The program has exited, but its descendant holds the pipes open.
            ("exited", "exit 0", 2, false),
        ] {
            let pid = directory.path().join(case);
            let started = pid.clone();
            let cancel = Cancellation::default();
            let signal = cancel.clone();
            let canceller = std::thread::spawn(move || {
                let running = (0..400).any(|_| {
                    std::thread::sleep(Duration::from_millis(25));
                    started.metadata().is_ok_and(|file| file.len() > 0)
                });
                if cancelled {
                    signal.cancel();
                }
                running
            });
            let script = format!("sleep 300 & echo $! > {}; {script}", pid.display());
            let error = run(
                Path::new("/bin/sh"),
                &["-c", &script],
                None,
                "fixture",
                Duration::from_secs(timeout),
                Some(&cancel),
            )
            .unwrap_err();
            assert!(canceller.join().unwrap(), "{case}: {error}");
            let pid = std::fs::read_to_string(pid).unwrap();
            assert!(gone(pid.trim()), "{case}: descendant {pid} is still alive");
        }
    }

    #[test]
    fn an_already_raised_signal_skips_spawning_entirely() {
        let cancel = Cancellation::default();
        cancel.cancel();
        // `true` would exit zero if it ran, so an Ok here would mean a subprocess
        // was spawned for a cycle already superseded; the short-circuit forbids that.
        let error = run(
            Path::new("/bin/sh"),
            &["-c", "true"],
            None,
            "fixture",
            Duration::from_secs(30),
            Some(&cancel),
        )
        .unwrap_err();
        assert!(error.contains("cancelled"), "{error}");
    }

    #[tokio::test]
    async fn usable_inside_a_host_runtime_and_closes_stdin() {
        let output = run(
            Path::new("/bin/sh"),
            &["-c", "cat; echo complete"],
            None,
            "fixture",
            Duration::from_secs(2),
            None,
        )
        .unwrap();
        assert_eq!(output, "complete\n");
    }

    #[test]
    fn nonzero_exit_preserves_stderr_even_when_input_is_rejected() {
        let error = run(
            Path::new("/bin/sh"),
            &["-c", "echo rejected >&2; exit 7"],
            Some(&vec![0; 1024 * 1024]),
            "fixture",
            Duration::from_secs(2),
            None,
        )
        .unwrap_err();
        assert!(error.contains("failed"), "{error}");
        assert!(error.contains("rejected"), "{error}");
    }
}
