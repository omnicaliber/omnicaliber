//! Owner: OCR/audio adapter maintainers. Keep process creation and lifecycle tests
//! here so every adapter bounds pipe I/O as well as child execution.
mod json;
#[cfg(debug_assertions)]
mod request_validation;

use crate::{cancellation::Cancellation, process_groups::Program};
pub(crate) use json::UniqueValue;
use std::{ffi::OsStr, path::Path, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::Command,
};

/// Begins the error for a program that the system couldn't launch.
pub(crate) const CANNOT_START: &str = "cannot start ";

pub(crate) fn serialize_request(request: &serde_json::Value) -> Result<Vec<u8>, String> {
    #[cfg(debug_assertions)]
    request_validation::validate(request)?;
    serde_json::to_vec(request).map_err(|error| error.to_string())
}

/// Run a subprocess adapter to completion, or until `cancel` is raised.
///
/// `cancel` is `None` for one-shot callers, whose behavior is exactly a bounded
/// `run_async`. When a host supplies a token (a watch cycle), raising it drops the
/// `run_async` future. Dropping a [`Program`] kills it, so the subprocess doesn't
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

pub(crate) async fn run_async<S: AsRef<OsStr>>(
    executable: &Path,
    args: &[S],
    input: Option<&[u8]>,
    name: &str,
    timeout: Duration,
    limit: Option<u64>,
) -> Result<String, String> {
    capture_async(executable, args, input, name, timeout, limit)
        .await
        .map(|output| output.stdout)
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

    #[tokio::test]
    async fn conversation_preserves_stderr_on_early_exit_and_protocol_failure() {
        for script in [
            "echo import-failed >&2; exit 7",
            "echo import-failed >&2; echo invalid-json; exec sleep 30",
        ] {
            let error = converse(
                Path::new("/bin/sh"),
                &["-c".into(), script.into()],
                &serde_json::json!({
                    "operation": "check-inputs@1", "protocol": 1, "export": "fixture",
                    "options": {}, "inputs": {}
                }),
                Duration::from_secs(3),
                |_| async { Ok(serde_json::json!({})) },
            )
            .await
            .unwrap_err();
            assert!(error.contains("import-failed"), "{error}");
            assert!(!error.contains("deadline"), "{error}");
        }
    }

    #[tokio::test]
    async fn conversation_stops_on_stderr_limit_without_waiting_for_deadline() {
        let error = converse(
            Path::new("/bin/sh"),
            &[
                "-c".into(),
                "head -c 8388609 /dev/zero >&2; exec sleep 30".into(),
            ],
            &serde_json::json!({
                "operation": "check-inputs@1", "protocol": 1, "export": "fixture",
                "options": {}, "inputs": {}
            }),
            Duration::from_secs(3),
            |_| async { Ok(serde_json::json!({})) },
        )
        .await
        .unwrap_err();
        assert!(error.contains("byte limit"));
        assert!(!error.contains("deadline"));
    }

    #[tokio::test]
    async fn conversation_retains_known_failure_when_descendant_holds_stderr() {
        let error = converse(
            Path::new("/bin/sh"),
            &[
                "-c".into(),
                "sleep 2 >&2 & echo import-failed >&2; echo invalid-json; wait".into(),
            ],
            &serde_json::json!({
                "operation": "check-inputs@1", "protocol": 1, "export": "fixture",
                "options": {}, "inputs": {}
            }),
            Duration::from_millis(250),
            |_| async { Ok(serde_json::json!({})) },
        )
        .await
        .unwrap_err();
        assert!(error.contains("import-failed"), "{error}");
        assert!(error.contains("expected value"), "{error}");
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

/// A bounded JSON-lines conversation, with one callback outstanding at a time.
pub(crate) async fn converse<F, Fut>(
    executable: &Path,
    args: &[String],
    request: &serde_json::Value,
    timeout: Duration,
    callback: F,
) -> Result<String, String>
where
    F: FnMut(serde_json::Value) -> Fut,
    Fut: std::future::Future<Output = Result<serde_json::Value, String>>,
{
    let mut program = Program::spawn(
        Command::new(executable)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped()),
    )
    .map_err(|error| format!("{CANNOT_START}semantic worker: {error}"))?;
    let stdin = program.child.stdin.take().ok_or("missing stdin")?;
    let stdout = program.child.stdout.take().ok_or("missing stdout")?;
    let stderr = program.child.stderr.take().ok_or("missing stderr")?;
    let mut diagnostic_bytes = Vec::new();
    let mut known_failure = None;
    let work = async {
        let conversation = exchange_messages(stdin, stdout, request, callback);
        let exchange = async {
            let result = conversation.await;
            if let Err(error) = &result {
                known_failure = Some(error.clone());
                let _ = program.kill().await;
            }
            // Keep draining stderr after a protocol failure, within the deadline.
            Ok::<_, String>(result)
        };
        let diagnostics = async {
            read_pipe(stderr, &mut diagnostic_bytes, Some(8 * 1_048_576))
                .await
                .map_err(|error| error.to_string())?;
            Ok::<_, String>(())
        };
        let (output, ()) = tokio::try_join!(exchange, diagnostics)?;
        let output = output?;
        let status = program.wait().await.map_err(|e| e.to_string())?;
        if !status.success() {
            return Err(format!("semantic worker failed ({status})"));
        }
        Ok(output)
    };
    let completion = tokio::time::timeout(timeout, Box::pin(work)).await;
    let error = match completion {
        Ok(Ok(output)) => return Ok(output),
        Ok(Err(error)) => error,
        Err(_) => known_failure.map_or_else(
            || "semantic worker deadline exceeded".to_owned(),
            |error| {
                format!("{error}; semantic worker deadline exceeded while draining diagnostics")
            },
        ),
    };
    let cleanup = program.kill().await;
    Err(format!(
        "{error}; stderr: {}; cleanup: {cleanup:?}",
        String::from_utf8_lossy(&diagnostic_bytes)
    ))
}

async fn exchange_messages<F, Fut>(
    mut stdin: tokio::process::ChildStdin,
    stdout: tokio::process::ChildStdout,
    request: &serde_json::Value,
    mut callback: F,
) -> Result<String, String>
where
    F: FnMut(serde_json::Value) -> Fut,
    Fut: std::future::Future<Output = Result<serde_json::Value, String>>,
{
    use tokio::io::{AsyncBufReadExt, BufReader};
    let mut initial = serialize_request(request)?;
    initial.push(b'\n');
    stdin.write_all(&initial).await.map_err(|e| e.to_string())?;
    let mut reader = BufReader::new(stdout.take(8 * 1_048_576 + 1));
    let mut total = 0;
    let mut failures = Vec::new();
    let mut ids = std::collections::BTreeSet::new();
    loop {
        let mut line = Vec::new();
        let size = reader
            .read_until(b'\n', &mut line)
            .await
            .map_err(|e| e.to_string())?;
        total += size;
        if size == 0 || total > 8 * 1_048_576 {
            return Err("semantic worker ended without a result or exceeded 8 MiB".to_owned());
        }
        let UniqueValue(mut message) = serde_json::from_slice(&line).map_err(|e| e.to_string())?;
        if message.get("operation").is_none() {
            if !failures.is_empty() {
                let result = message
                    .get_mut("result")
                    .ok_or("worker failed after model callback")?;
                let errors = result
                    .as_object_mut()
                    .ok_or("invalid worker result")?
                    .entry("errors")
                    .or_insert_with(|| serde_json::json!([]));
                errors
                    .as_array_mut()
                    .ok_or("invalid worker errors")?
                    .extend(failures);
            }
            drop(stdin);
            let mut trailing = Vec::new();
            reader
                .read_to_end(&mut trailing)
                .await
                .map_err(|e| e.to_string())?;
            if total + trailing.len() > 8 * 1_048_576
                || trailing.iter().any(|byte| !byte.is_ascii_whitespace())
            {
                return Err("unexpected data after worker result".into());
            }
            return Ok(message.to_string());
        }
        let id = callback_id(&message, &mut ids)?;
        let reply = match callback(message).await {
            Ok(result) => serde_json::json!({"id": id, "result": result}),
            Err(error) => {
                failures.push(serde_json::json!(error));
                serde_json::json!({"id": id, "error": error})
            }
        };
        let mut bytes = reply.to_string().into_bytes();
        bytes.push(b'\n');
        stdin.write_all(&bytes).await.map_err(|e| e.to_string())?;
    }
}

fn callback_id(
    message: &serde_json::Value,
    ids: &mut std::collections::BTreeSet<String>,
) -> Result<String, String> {
    let id = message
        .get("id")
        .and_then(serde_json::Value::as_str)
        .ok_or("callback requires an id")?
        .to_owned();
    if id.is_empty() || id.len() > 128 || !ids.insert(id.clone()) || ids.len() > 1024 {
        return Err("invalid, duplicate, or excessive callback ids".into());
    }
    Ok(id)
}
