//! One long-lived plugin process that answers requests in order (ADR 0062).
//!
//! Dropping a session kills its process, so an abandoned exchange can't leave a
//! late answer for the next request. Only a caller that read every answer should
//! keep the session.
use super::{
    CANNOT_START,
    encoding::{PREFIX, decode, encode},
};
use crate::{config::plugins::Encoding, process_groups::Program};
use serde_json::{Value, json};
use std::{collections::BTreeSet, future::Future, path::Path, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{ChildStderr, ChildStdin, ChildStdout, Command},
    time::Instant,
};

/// How much of the end of a request's standard error a failure quotes.
const DIAGNOSTIC_BYTES: usize = 64 * 1024;
/// How long to read the rest of standard error after a process closes its output.
const DRAIN: Duration = Duration::from_secs(1);

/// Why a process stopped answering. The session is unusable afterwards.
#[derive(Debug)]
pub(crate) struct Stopped {
    pub(crate) message: String,
    /// The process ended, or wrote something that isn't an answer, before it asked
    /// the host for a decision. If it had answered earlier requests, the cause may
    /// be one of those, so another process can try again at no cost.
    pub(crate) retry: bool,
}

/// What one answer may use.
#[derive(Clone, Copy)]
pub(crate) struct Limits {
    pub(crate) timeout: Duration,
    /// Output bytes, including callbacks.
    pub(crate) bytes: usize,
    /// Whether the worker may ask the host for decisions before it answers.
    pub(crate) callbacks: bool,
}

pub(crate) struct Session {
    name: String,
    encoding: Encoding,
    program: Program,
    /// Closed once the process stops reading it.
    stdin: Option<ChildStdin>,
    stdout: BufReader<ChildStdout>,
    stderr: Option<ChildStderr>,
    /// The part of the next message that has arrived.
    incoming: Vec<u8>,
    outgoing: Vec<u8>,
    /// How much of `outgoing` the process has accepted.
    sent: usize,
    diagnostics: Vec<u8>,
    requests: u64,
    /// Whether the current request has asked the host for a decision.
    asked: bool,
}

impl Session {
    pub(crate) fn start(
        executable: &Path,
        args: &[String],
        name: &str,
        encoding: Encoding,
    ) -> Result<Self, String> {
        let mut program = Program::spawn(
            Command::new(executable)
                .args(args)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped()),
        )
        .map_err(|error| format!("{CANNOT_START}{name} ({}): {error}", executable.display()))?;
        let stdout = program.child.stdout.take().ok_or("missing stdout")?;
        Ok(Self {
            name: name.to_owned(),
            encoding,
            stdin: program.child.stdin.take(),
            stdout: BufReader::new(stdout),
            stderr: program.child.stderr.take(),
            program,
            incoming: Vec::new(),
            outgoing: Vec::new(),
            sent: 0,
            diagnostics: Vec::new(),
            requests: 0,
            asked: false,
        })
    }

    /// How many requests this process has received.
    pub(crate) const fn requests(&self) -> u64 {
        self.requests
    }

    #[cfg(test)]
    pub(crate) fn id(&self) -> u32 {
        self.program.child.id().unwrap_or_default()
    }

    /// Whether the current request has asked the host for a decision. Those may
    /// cost money, so a request that did must not run again.
    pub(crate) const fn asked(&self) -> bool {
        self.asked
    }

    /// Whether the process is still running.
    pub(crate) fn running(&mut self) -> bool {
        matches!(self.program.try_wait(), Ok(None))
    }

    /// Tell the process that no more requests will come.
    pub(crate) fn close(&mut self) {
        self.stdin = None;
    }

    /// Queue one serialized request. [`Self::answer`] sends it while it reads, so
    /// a process that writes before it finishes reading can't block both sides.
    pub(crate) fn request(&mut self, message: Vec<u8>) {
        self.requests += 1;
        self.asked = false;
        self.diagnostics.clear();
        self.queue(message);
    }

    fn queue(&mut self, message: Vec<u8>) {
        if self.sent == self.outgoing.len() {
            self.outgoing = message;
        } else {
            self.outgoing.drain(..self.sent);
            self.outgoing.extend_from_slice(&message);
        }
        self.sent = 0;
    }

    /// Read the next answer. `callback` serves the decisions that the worker asks
    /// for first, and any that failed are added to the answer's `errors`.
    pub(crate) async fn answer<F, Fut>(
        &mut self,
        limits: Limits,
        mut callback: F,
    ) -> Result<Value, Stopped>
    where
        F: FnMut(Value) -> Fut,
        Fut: Future<Output = Result<Value, String>>,
    {
        let deadline = Instant::now().checked_add(limits.timeout);
        let read = self.exchange(limits, &mut callback);
        let result = match deadline {
            Some(deadline) => tokio::time::timeout_at(deadline, read).await,
            None => Ok(read.await),
        };
        match result {
            Ok(Ok(answer)) => Ok(answer),
            Ok(Err(None)) => Err(self.ended(deadline).await),
            Ok(Err(Some(error))) => {
                self.drain().await;
                let mut stopped = self.stopped(&error);
                stopped.retry = !self.asked;
                Err(stopped)
            }
            Err(_) => {
                let written = match &self.incoming[..] {
                    [] => String::new(),
                    partial => format!(" inside a message: {:?}", excerpt(partial)),
                };
                let message = format!("timed out after {:?}{written}", limits.timeout);
                Err(self.stopped(&message))
            }
        }
    }

    /// Fail when the process wrote more than the answers that it was asked for.
    pub(crate) fn settled(&self) -> Result<(), Stopped> {
        let extra = self.stdout.buffer();
        let settled = match self.encoding {
            Encoding::Json => extra.iter().all(u8::is_ascii_whitespace),
            Encoding::Msgpack => extra.is_empty(),
        };
        if settled {
            Ok(())
        } else {
            Err(self.stopped("wrote more to standard output than its answers"))
        }
    }

    /// `Err(None)` means that the process closed its output.
    async fn exchange<F, Fut>(
        &mut self,
        limits: Limits,
        callback: &mut F,
    ) -> Result<Value, Option<String>>
    where
        F: FnMut(Value) -> Fut,
        Fut: Future<Output = Result<Value, String>>,
    {
        let mut bytes = 0;
        let mut failures = Vec::new();
        let mut ids = BTreeSet::new();
        loop {
            let written = self.message(limits.bytes, &mut bytes).await?;
            let body = match self.encoding {
                Encoding::Json if written.iter().all(u8::is_ascii_whitespace) => continue,
                Encoding::Json => &written[..],
                Encoding::Msgpack => &written[PREFIX..],
            };
            let mut message =
                decode(self.encoding, body).map_err(|error| self.unreadable(&error, &written))?;
            if message.get("operation").is_none() {
                report_failures(&mut message, failures)?;
                return Ok(message);
            }
            if !limits.callbacks {
                return Err(Some(
                    "asked the host for a decision, but the rule declares no services".into(),
                ));
            }
            let id = callback_id(&message, &mut ids)?;
            self.asked = true;
            let reply = match callback(message).await {
                Ok(result) => json!({"id": id, "result": result}),
                Err(error) => {
                    failures.push(json!(error));
                    json!({"id": id, "error": error})
                }
            };
            self.queue(encode(self.encoding, &reply)?);
        }
    }

    fn unreadable(&self, error: &str, written: &[u8]) -> String {
        let expected = match self.encoding {
            Encoding::Json => "a line to standard output that isn't a JSON response",
            Encoding::Msgpack => "bytes to standard output that aren't a MessagePack response",
        };
        format!(
            "wrote {expected} ({error}): {:?}; send logs to standard error",
            excerpt(written)
        )
    }

    /// Read one message while sending queued input and collecting diagnostics.
    /// A `MessagePack` message keeps its length prefix.
    async fn message(
        &mut self,
        limit: usize,
        total: &mut usize,
    ) -> Result<Vec<u8>, Option<String>> {
        self.incoming.clear();
        loop {
            let sending = self.sent < self.outgoing.len() && self.stdin.is_some();
            // Each branch does one cancellation-safe step, so a branch that loses
            // the race drops no bytes.
            tokio::select! {
                read = self.stdout.fill_buf() => {
                    let available = read.map_err(|error| format!("output failed: {error}"))?;
                    if available.is_empty() {
                        return match self.encoding {
                            _ if self.incoming.is_empty() => Err(None),
                            // The last line may lack its newline.
                            Encoding::Json => Ok(std::mem::take(&mut self.incoming)),
                            Encoding::Msgpack => Err(Some(
                                self.unreadable("the output ended early", &self.incoming),
                            )),
                        };
                    }
                    let (taken, complete) = match self.encoding {
                        Encoding::Json => match memchr::memchr(b'\n', available) {
                            Some(end) => (end + 1, true),
                            None => (available.len(), false),
                        },
                        Encoding::Msgpack => {
                            let wanted =
                                declared(&self.incoming).unwrap_or(PREFIX) - self.incoming.len();
                            let taken = wanted.min(available.len());
                            // The prefix alone is never a message.
                            (taken, taken == wanted && self.incoming.len() >= PREFIX)
                        }
                    };
                    self.incoming.extend_from_slice(&available[..taken]);
                    self.stdout.consume(taken);
                    *total += taken;
                    if self.encoding == Encoding::Msgpack
                        && let Some(error) = not_a_message(&self.incoming, limit)
                    {
                        self.incoming.extend_from_slice(self.stdout.buffer());
                        return Err(Some(self.unreadable(error, &self.incoming)));
                    }
                    if *total > limit {
                        return Err(Some("worker output exceeds byte limit".into()));
                    }
                    if complete {
                        return Ok(std::mem::take(&mut self.incoming));
                    }
                }
                written = write_some(self.stdin.as_mut(), &self.outgoing[self.sent..]), if sending => {
                    match written {
                        Ok(count) if count > 0 => self.sent += count,
                        // Its output or exit status says more than the closed pipe.
                        _ => self.stdin = None,
                    }
                }
                open = collect(&mut self.stderr, &mut self.diagnostics), if self.stderr.is_some() => {
                    if !open {
                        self.stderr = None;
                    }
                }
            }
        }
    }

    /// Describe a process that closed its output.
    async fn ended(&mut self, deadline: Option<Instant>) -> Stopped {
        // Read the pipes before reaping the process: until then, its ID still
        // names the group that holds them open.
        self.drain().await;
        let wait = self.program.wait();
        let status = match deadline {
            Some(deadline) => tokio::time::timeout_at(deadline, wait).await.ok(),
            None => Some(wait.await),
        };
        let mut stopped = self.stopped(&match &status {
            Some(Ok(status)) if status.success() => {
                "ended without answering; a worker answers requests until its input ends".to_owned()
            }
            Some(Ok(status)) => format!("failed ({status})"),
            Some(Err(error)) => format!("failed: {error}"),
            None => "closed its output without answering, and kept running".into(),
        });
        stopped.retry = status.is_some() && !self.asked;
        stopped
    }

    async fn drain(&mut self) {
        let _ = tokio::time::timeout(DRAIN, async {
            while self.stderr.is_some() {
                if !collect(&mut self.stderr, &mut self.diagnostics).await {
                    self.stderr = None;
                }
            }
        })
        .await;
    }

    fn stopped(&self, problem: &str) -> Stopped {
        let detail = String::from_utf8_lossy(&self.diagnostics);
        let detail = detail.trim();
        // A request can carry several rules, so don't present this as one rule's.
        let label = if detail.is_empty() {
            ""
        } else {
            "; worker's standard error: "
        };
        Stopped {
            message: format!("{} {problem}{label}{detail}", self.name),
            retry: false,
        }
    }
}

/// The size of a `MessagePack` message with its prefix, once the prefix is there.
fn declared(message: &[u8]) -> Option<usize> {
    let prefix = message.first_chunk::<PREFIX>()?;
    let length = usize::try_from(u32::from_be_bytes(*prefix)).unwrap_or(usize::MAX);
    Some(length.saturating_add(PREFIX))
}

/// Why these bytes can't start a `MessagePack` message. Text that a worker prints
/// reads as a length, and waiting for that many bytes would hide the text.
fn not_a_message(message: &[u8], limit: usize) -> Option<&'static str> {
    let size = declared(message)?;
    if size == PREFIX {
        Some("an empty message")
    } else if size > limit {
        Some("the length exceeds the byte limit")
    } else {
        // Every message is a map.
        let first = message.get(PREFIX)?;
        (!matches!(first, 0x80..=0x8F | 0xDE | 0xDF)).then_some("not a map")
    }
}

async fn write_some(stdin: Option<&mut ChildStdin>, bytes: &[u8]) -> std::io::Result<usize> {
    match stdin {
        Some(stdin) => stdin.write(bytes).await,
        None => Ok(0),
    }
}

/// Keep the end of the process's diagnostics. Return false when they end.
async fn collect(pipe: &mut Option<impl AsyncRead + Unpin>, diagnostics: &mut Vec<u8>) -> bool {
    let Some(pipe) = pipe else { return false };
    let mut chunk = [0; 4096];
    let Ok(count @ 1..) = pipe.read(&mut chunk).await else {
        return false;
    };
    diagnostics.extend_from_slice(&chunk[..count]);
    let excess = diagnostics.len().saturating_sub(DIAGNOSTIC_BYTES);
    diagnostics.drain(..excess);
    true
}

fn excerpt(line: &[u8]) -> String {
    String::from_utf8_lossy(line)
        .trim_end()
        .chars()
        .take(200)
        .collect()
}

fn report_failures(message: &mut Value, failures: Vec<Value>) -> Result<(), String> {
    if failures.is_empty() {
        return Ok(());
    }
    message
        .get_mut("result")
        .ok_or("failed after a model callback")?
        .as_object_mut()
        .ok_or("returned an invalid result")?
        .entry("errors")
        .or_insert_with(|| json!([]))
        .as_array_mut()
        .ok_or("returned invalid errors")?
        .extend(failures);
    Ok(())
}

fn callback_id(message: &Value, ids: &mut BTreeSet<String>) -> Result<String, String> {
    let id = message
        .get("id")
        .and_then(Value::as_str)
        .ok_or("sent a callback without an id")?
        .to_owned();
    if id.is_empty() || id.len() > 128 || !ids.insert(id.clone()) || ids.len() > 1024 {
        return Err("sent invalid, duplicate, or excessive callback ids".into());
    }
    Ok(id)
}

#[cfg(all(test, unix))]
mod tests {
    #![allow(clippy::unwrap_used, reason = "test fixtures")]
    use super::*;

    const LIMITS: Limits = Limits {
        timeout: Duration::from_secs(5),
        bytes: 1024 * 1024,
        callbacks: true,
    };

    fn shell(script: &str) -> Session {
        session(script, Encoding::Json)
    }

    fn session(script: &str, encoding: Encoding) -> Session {
        Session::start(
            Path::new("/bin/sh"),
            &["-c".into(), script.into()],
            "fixture",
            encoding,
        )
        .unwrap()
    }

    async fn ask(session: &mut Session, limits: Limits) -> Result<Value, Stopped> {
        session.request(b"{}\n".to_vec());
        session.answer(limits, |_| async { Ok(json!({})) }).await
    }

    #[tokio::test]
    async fn one_process_answers_many_requests() {
        let mut session = shell(r#"n=0; while read -r _; do n=$((n+1)); echo "{\"n\":$n}"; done"#);
        for expected in 1..=3 {
            assert_eq!(
                ask(&mut session, LIMITS).await.unwrap(),
                json!({"n": expected})
            );
            session.settled().unwrap();
        }
        assert_eq!(session.requests(), 3);
        assert!(session.running());
    }

    #[tokio::test]
    async fn reads_both_outputs_while_sending_a_large_request() {
        let mut session = shell(
            r#"head -c 300000 /dev/zero | tr '\0' ' '; head -c 300000 /dev/zero >&2; read -r _; echo '{"ok":true}'"#,
        );
        session.request([vec![b'x'; 1024 * 1024], vec![b'\n']].concat());
        let answer = session.answer(LIMITS, |_| async { Ok(json!({})) }).await;
        assert_eq!(answer.unwrap(), json!({"ok": true}));
    }

    /// What a worker that writes `MessagePack` gets back for these bytes.
    async fn msgpack(script: &str) -> Result<Value, Stopped> {
        let mut session = session(script, Encoding::Msgpack);
        session.request(encode(Encoding::Msgpack, &json!({"n": 1})).unwrap());
        let answer = session.answer(LIMITS, |_| async { Ok(json!({})) }).await?;
        session.settled().map(|()| answer)
    }

    #[tokio::test]
    async fn msgpack_messages_keep_their_boundaries() {
        let mut session = session("exec cat", Encoding::Msgpack);
        // More than a pipe holds, then a message that has newlines in its length.
        for text in ["x".repeat(300_000), "y".repeat(0x0A0A - 9)] {
            let message = json!({"text": text});
            session.request(encode(Encoding::Msgpack, &message).unwrap());
            let answer = session.answer(LIMITS, |_| async { Ok(json!({})) }).await;
            assert_eq!(answer.unwrap(), message);
            session.settled().unwrap();
        }
    }

    #[tokio::test]
    async fn msgpack_that_is_not_a_response_is_a_failure() {
        for (script, expected) in [
            ("echo debugging; exec sleep 30", "debugging"),
            (r#"echo '{"protocol":2}'; exec sleep 30"#, "protocol"),
            (r"printf '\nDebug\n'; exec sleep 30", "\\nDebug"),
            (r"printf '\0\0\0\2hi'; exec sleep 30", "not a map"),
            (r"printf '\0\0\0\2\201'", "ended early"),
            (r"printf '\0\0\0\0'; exec sleep 30", "empty message"),
            (r"printf '\0\0\0\2\200\001'; exec sleep 30", "bytes follow"),
            (
                r"printf '\0\0\0\001\200x'; exec sleep 30",
                "more to standard output",
            ),
            (r"printf '\001\0\0\0'; exec sleep 30", "byte limit"),
        ] {
            let error = msgpack(script).await.unwrap_err();
            assert!(error.message.contains(expected), "{script}: {error:?}");
            assert!(!error.message.contains("timed out"), "{script}: {error:?}");
        }
    }

    #[tokio::test]
    async fn a_timeout_shows_an_unfinished_message() {
        let limits = Limits {
            timeout: Duration::from_millis(500),
            ..LIMITS
        };
        for encoding in [Encoding::Json, Encoding::Msgpack] {
            let mut session = session("printf hi; exec sleep 30", encoding);
            let error = ask(&mut session, limits).await.unwrap_err();
            assert!(error.message.contains("timed out"), "{error:?}");
            assert!(error.message.contains("\"hi\""), "{error:?}");
        }
    }

    #[tokio::test]
    async fn a_crash_reports_its_status_and_diagnostics() {
        let mut session = shell("read -r _; echo import-failed >&2; exit 7");
        let error = ask(&mut session, LIMITS).await.unwrap_err();
        assert!(error.message.contains("import-failed"), "{error:?}");
        assert!(error.message.contains('7'), "{error:?}");
        assert!(error.retry);
        assert!(!session.running());
    }

    #[tokio::test]
    async fn text_that_is_not_a_response_is_a_failure() {
        let mut session = shell("read -r _; echo import-failed >&2; echo debugging; exec sleep 30");
        let error = ask(&mut session, LIMITS).await.unwrap_err();
        assert!(error.message.contains("\"debugging\""), "{error:?}");
        assert!(!error.message.contains("timed out"), "{error:?}");
        assert!(error.retry);
    }

    #[tokio::test]
    async fn each_answer_has_its_own_deadline() {
        let limits = Limits {
            timeout: Duration::from_millis(1500),
            ..LIMITS
        };
        let mut session = shell(
            "read -r _; sleep 1; echo '{}'; sleep 1; echo '{}'; echo stalled >&2; exec sleep 30",
        );
        session.request(b"{}\n".to_vec());
        for _ in 0..2 {
            session
                .answer(limits, |_| async { Ok(json!({})) })
                .await
                .unwrap();
        }
        let started = Instant::now();
        let error = session
            .answer(limits, |_| async { Ok(json!({})) })
            .await
            .unwrap_err();
        assert!(error.message.contains("timed out"), "{error:?}");
        assert!(error.message.contains("stalled"), "{error:?}");
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[tokio::test]
    async fn output_limits_and_extra_answers_are_failures() {
        let mut endless = shell("read -r _; exec yes");
        let limits = Limits { bytes: 1, ..LIMITS };
        let error = ask(&mut endless, limits).await.unwrap_err();
        assert!(error.message.contains("byte limit"), "{error:?}");

        let mut talkative = shell("read -r _; printf '{}\\n{}\\n'; exec sleep 30");
        ask(&mut talkative, LIMITS).await.unwrap();
        assert!(talkative.settled().is_err());
    }

    #[tokio::test]
    async fn callbacks_need_a_declared_service() {
        let script = r#"read -r _; echo '{"operation":"decide@1","id":"a"}'; read -r reply; printf '{"reply":%s}\n' "$reply""#;
        let answer = ask(&mut shell(script), LIMITS).await.unwrap();
        assert_eq!(answer["reply"], json!({"id": "a", "result": {}}));
        let asks_then_ends = r#"read -r _; echo '{"operation":"decide@1","id":"a"}'"#;
        let error = ask(&mut shell(asks_then_ends), LIMITS).await.unwrap_err();
        assert!(!error.retry, "{error:?}");
        let limits = Limits {
            callbacks: false,
            ..LIMITS
        };
        let error = ask(&mut shell(script), limits).await.unwrap_err();
        assert!(error.message.contains("declares no services"), "{error:?}");
    }
}
