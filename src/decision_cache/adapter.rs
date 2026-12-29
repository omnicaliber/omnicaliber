//! Stage a single native check through a host-selected cache adapter.
use std::{
    path::PathBuf,
    process::Stdio,
    time::{Duration, Instant},
};

use crate::{decision_cache::RemoteDecision, process_groups};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    sync::{mpsc, oneshot},
    task::JoinHandle,
    time::timeout,
};

const DEADLINE: Duration = Duration::from_secs(120);
const MAX_KEYS: usize = 256;
const UNAVAILABLE: &str = "remote cache lookup failed";

/// Create private storage for one check.
///
/// # Errors
/// Returns an error if the temporary directory cannot be created.
pub fn staging_directory() -> Result<tempfile::TempDir, String> {
    let mut builder = tempfile::Builder::new();
    builder.prefix("omnicaliber-remote-");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        builder.permissions(std::fs::Permissions::from_mode(0o700));
    }
    builder
        .tempdir()
        .map_err(|e| format!("cannot stage remote cache: {e}"))
}

type Answer = Option<RemoteDecision>;

struct Request {
    queued: Instant,
    key: String,
    reply: oneshot::Sender<Answer>,
}

/// Batches eligible requests from one check.
#[derive(Clone)]
pub struct Lookup(mpsc::Sender<Request>);

impl Lookup {
    /// Read one decision or confirm a miss.
    /// # Errors
    /// Returns a failure if the adapter cannot answer the batch.
    pub async fn get(self, key: String) -> Result<Answer, String> {
        let (reply, receive) = oneshot::channel();
        self.0
            .send(Request {
                queued: Instant::now(),
                key,
                reply,
            })
            .await
            .map_err(|_| UNAVAILABLE)?;
        receive.await.map_err(|_| UNAVAILABLE.into())
    }
}

/// A host-authorized adapter process for one private staging directory.
pub struct Session {
    adapter: PathBuf,
    name: String,
    directory: PathBuf,
    publish: bool,
    worker: Option<JoinHandle<Result<(), String>>>,
}

/// Counts acknowledged by the adapter after publication.
#[derive(serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    /// Newly stored entries.
    pub inserted: u64,
    /// Entries already present.
    pub existing: u64,
}

/// Result of closing the reader and optionally publishing.
#[derive(serde::Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Publication {
    /// No write was requested or evaluation failed.
    Skipped,
    /// The adapter acknowledged the write, including an empty batch.
    Published(Receipt),
    /// The adapter exited successfully without counts.
    MissingReceipt,
    /// The response did not satisfy the receipt contract.
    InvalidReceipt,
    /// The write did not complete successfully.
    Failed,
}

fn executable() -> Option<PathBuf> {
    std::env::var_os("OMNICALIBER_CACHE_ADAPTER")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
}

async fn response(
    mut command: tokio::process::Command,
) -> Result<(std::process::ExitStatus, Vec<u8>), &'static str> {
    let (input, stdout, exit) =
        process_groups::duplex(command.stderr(Stdio::null())).map_err(|_| "startup")?;
    drop(input);
    timeout(DEADLINE, async {
        let mut bytes = Vec::new();
        stdout
            .take(1025)
            .read_to_end(&mut bytes)
            .await
            .map_err(|_| "unknown")?;
        if bytes.len() > 1024 {
            return Err("oversized");
        }
        Ok((exit.await.map_err(|_| "unknown")?, bytes))
    })
    .await
    .unwrap_or(Err("connectivity"))
}

/// Ask the selected adapter to verify one role without starting an evaluation.
/// # Errors
/// Returns only fixed reason codes, including unknown for unsupported probes.
pub async fn probe(
    remote: &str,
    publisher: bool,
    directory: &std::path::Path,
) -> Result<(), &'static str> {
    let mut command = tokio::process::Command::new(executable().ok_or("startup")?);
    command
        .args([
            if publisher {
                "probe-publisher"
            } else {
                "probe-reader"
            },
            remote,
        ])
        .arg(directory);
    let (status, bytes) = response(command).await?;
    match status.code() {
        Some(0) if bytes == b"allowed\n" => Ok(()),
        Some(10) => Err("denied"),
        Some(11) => Err("connectivity"),
        _ => Err("unknown"),
    }
}

impl Session {
    /// Start the adapter selected by the host in a fresh, private directory.
    /// The caller keeps the directory alive through publication.
    /// # Errors
    /// Rejects invalid host settings, missing authorization or a failed pull.
    pub async fn open(remote: &str, directory: PathBuf) -> Result<(Self, Lookup), String> {
        let adapter = executable()
            .ok_or("remote cache requires an absolute OMNICALIBER_CACHE_ADAPTER path")?;
        let publish = match std::env::var("OMNICALIBER_CACHE_PUBLISH").as_deref() {
            Ok("1") => true,
            Ok("0") | Err(std::env::VarError::NotPresent) => false,
            _ => return Err("OMNICALIBER_CACHE_PUBLISH must be 0 or 1".into()),
        };
        let mut session = Session {
            adapter,
            name: remote.to_owned(),
            directory,
            publish,
            worker: None,
        };
        let lookup = session.start().await?;
        if !session
            .cache_dir()
            .symlink_metadata()
            .is_ok_and(|m| m.is_dir())
        {
            return Err("remote cache pull did not stage a cache directory".into());
        }
        Ok((session, lookup))
    }

    /// Location of the staged cache for this check.
    #[must_use]
    pub fn cache_dir(&self) -> PathBuf {
        self.directory.join("cache")
    }

    fn command(&self, operation: &str) -> tokio::process::Command {
        let mut command = tokio::process::Command::new(&self.adapter);
        command
            .stderr(Stdio::null())
            .args([operation, &self.name])
            .arg(&self.directory);
        command
    }

    async fn start(&mut self) -> Result<Lookup, String> {
        let (mut input, stdout, exit) = process_groups::duplex(&mut self.command("pull"))
            .map_err(|_| "cannot start remote cache pull")?;
        let mut output = BufReader::new(stdout);
        let mut ready = [0; 6];
        timeout(DEADLINE, output.read_exact(&mut ready))
            .await
            .map_err(|_| "remote cache pull timed out")?
            .map_err(|_| "remote cache pull failed")?;
        if &ready != b"ready\n" {
            return Err("remote cache pull failed: invalid handshake".into());
        }
        let (sender, mut requests) = mpsc::channel::<Request>(MAX_KEYS);
        let mut trace = std::env::var_os("OMNICALIBER_CACHE_TRACE_DIR")
            .map(|dir| std::fs::File::create_new(PathBuf::from(dir).join("batches.jsonl")))
            .transpose()
            .map_err(|_| "cannot create batch trace")?;
        self.worker = Some(tokio::spawn(async move {
            let mut groups = 0;
            while let Some(first) = requests.recv().await {
                let start = Instant::now();
                let queue = start.duration_since(first.queued);
                let batch = collect(first, &mut requests).await;
                let keys = batch.len();
                let sent = Instant::now();
                let first_group = groups + 1;
                let result = timeout(
                    DEADLINE,
                    exchange(batch, &mut input, &mut output, &mut groups),
                )
                .await
                .unwrap_or_else(|_| Err("remote cache lookup timed out".into()));
                if let Some(file) = &mut trace {
                    use std::io::Write as _;
                    let event = serde_json::json!({
                        "first_group": first_group, "last_group": groups, "keys": keys,
                        "queue_us": queue.as_micros(), "collect_us": (sent-start).as_micros(),
                        "exchange_us": sent.elapsed().as_micros(),
                        "hits": result.as_ref().ok(), "misses": result.as_ref().ok().map(|hits| keys-hits),
                        "outcome": match &result {
                            Ok(_) => "ok",
                            Err(e) if e == "remote cache lookup timed out" => "timeout",
                            Err(_) => "failure",
                        }
                    });
                    writeln!(file, "{event}").map_err(|_| "cannot write batch trace")?;
                }
                result?;
            }
            drop(input);
            let mut extra = [0; 1];
            if output.read(&mut extra).await.map_err(|_| UNAVAILABLE)? != 0
                || !exit.await.map_err(|_| UNAVAILABLE)?.success()
            {
                return Err(UNAVAILABLE.into());
            }
            Ok(())
        }));
        Ok(Lookup(sender))
    }

    /// Drop all lookup handles first. Allow publication only after successful evaluation.
    /// # Errors
    /// Reports reader shutdown failures. The result describes publication.
    pub async fn finish(mut self, successful: bool) -> Result<Publication, String> {
        // All evaluator handles have dropped. Close the reader before publication.
        if let Some(worker) = &mut self.worker {
            timeout(DEADLINE, worker)
                .await
                .map_err(|_| "remote cache shutdown timed out")?
                .map_err(|_| UNAVAILABLE)??;
        }
        if !successful || !self.publish {
            return Ok(Publication::Skipped);
        }
        Ok(match response(self.command("publish")).await {
            Err("oversized") => Publication::InvalidReceipt,
            Ok((status, bytes)) if status.success() => {
                if bytes.is_empty() {
                    Publication::MissingReceipt
                } else if !bytes.trim_ascii_start().starts_with(b"{") {
                    Publication::InvalidReceipt
                } else {
                    serde_json::from_slice::<Receipt>(&bytes)
                        .ok()
                        .filter(|r| r.inserted.checked_add(r.existing).is_some())
                        .map_or(Publication::InvalidReceipt, Publication::Published)
                }
            }
            _ => Publication::Failed,
        })
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Some(worker) = &self.worker {
            worker.abort();
        }
    }
}

async fn collect(first: Request, requests: &mut mpsc::Receiver<Request>) -> Vec<Request> {
    let mut batch = vec![first];
    let deadline = tokio::time::Instant::now() + Duration::from_millis(2);
    while batch.len() < MAX_KEYS {
        let remaining = MAX_KEYS - batch.len();
        match tokio::time::timeout_at(deadline, requests.recv_many(&mut batch, remaining)).await {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
    }
    batch
}

async fn exchange(
    batch: Vec<Request>,
    input: &mut (impl tokio::io::AsyncWrite + Unpin),
    output: &mut (impl tokio::io::AsyncBufRead + Unpin),
    groups: &mut usize,
) -> Result<usize, String> {
    let keys: Vec<_> = batch.iter().map(|request| &request.key).collect();
    let mut pending = vec![keys.as_slice()];
    let mut rows = Vec::with_capacity(keys.len());
    while let Some(group) = pending.pop() {
        let mut line = serde_json::to_vec(group).map_err(|_| UNAVAILABLE)?;
        line.push(b'\n');
        *groups += 1;
        input.write_all(&line).await.map_err(|_| UNAVAILABLE)?;
        line.clear();
        output
            .take(32 * 1024 * 1024 + 1)
            .read_until(b'\n', &mut line)
            .await
            .map_err(|_| UNAVAILABLE)?;
        if line.len() > 32 * 1024 * 1024 || line.last() != Some(&b'\n') {
            return Err(UNAVAILABLE.into());
        }
        if line == b"split\n" && group.len() > 1 {
            let (left, right) = group.split_at(group.len() / 2);
            pending.extend([right, left]);
            continue;
        }
        let answers: Vec<(String, Answer)> =
            serde_json::from_slice(&line).map_err(|_| UNAVAILABLE)?;
        if !answers.iter().map(|(key, _)| key).eq(group.iter().copied()) {
            return Err("remote cache returned mismatched decision keys".into());
        }
        rows.extend(answers);
    }
    // No miss may start paid work until all parts have arrived.
    let hits = rows.iter().filter(|(_, answer)| answer.is_some()).count();
    for (request, (_, answer)) in batch.into_iter().zip(rows) {
        let _ = request.reply.send(answer);
    }
    Ok(hits)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn split_batches_release_misses_only_after_all_parts_validate() {
        for valid in [true, false] {
            let (first, a) = oneshot::channel();
            let (second, b) = oneshot::channel();
            let batch = vec![
                Request {
                    queued: Instant::now(),
                    key: "a".into(),
                    reply: first,
                },
                Request {
                    queued: Instant::now(),
                    key: "b".into(),
                    reply: second,
                },
            ];
            let mut sent = Vec::new();
            let last = if valid { "b" } else { "a" };
            let reply = format!("split\n[[\"a\",null]]\n[[\"{last}\",null]]\n");
            let mut groups = 0;
            let result = exchange(batch, &mut sent, &mut reply.as_bytes(), &mut groups).await;
            assert_eq!(groups, 3);
            assert_eq!(sent, b"[\"a\",\"b\"]\n[\"a\"]\n[\"b\"]\n");
            assert_eq!(result.is_ok(), valid);
            for receiver in [a, b] {
                assert_eq!(matches!(receiver.await, Ok(None)), valid);
            }
        }
    }
}
