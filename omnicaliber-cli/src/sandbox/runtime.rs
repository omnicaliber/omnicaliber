//! The CLI supervises compilation and calls in a copy of itself. Only portable
//! bytes cross the pipe. Compiled code lives for one lint invocation.
use super::Limits;
use crate::Cancellation;
use anyhow::{Context, Result, ensure};
use omnicaliber_core::plugins::Component;
#[cfg(feature = "wasmtime")]
use omnicaliber_wasm_sandbox::{Capabilities, Sandbox};
use serde_json::Value;
use std::{
    io::{Read, Write},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::{Mutex, mpsc},
    time::Duration,
};

const RESPONSE: usize = 4 << 20;
const REQUEST: usize = 16 << 20;

fn read(input: &mut impl Read, max: usize) -> Result<Vec<u8>> {
    let mut length = [0; 4];
    input.read_exact(&mut length)?;
    let len = u32::from_le_bytes(length) as usize;
    ensure!(len <= max, "frame exceeds {max} bytes");
    let mut bytes = vec![0; len];
    input.read_exact(&mut bytes)?;
    Ok(bytes)
}

fn write(output: &mut impl Write, bytes: &[u8]) -> Result<()> {
    output.write_all(&u32::try_from(bytes.len())?.to_le_bytes())?;
    output.write_all(bytes)?;
    output.flush()?;
    Ok(())
}

#[cfg(not(feature = "wasmtime"))]
pub(super) async fn serve() -> Result<()> {
    anyhow::bail!("CLI built without Wasmtime")
}

#[cfg(feature = "wasmtime")]
pub(super) async fn serve() -> Result<()> {
    let mut input = std::io::stdin();
    let mut output = std::io::stdout();
    let limits: Limits = serde_json::from_slice(&read(&mut input, 1024)?)?;
    limits.validate()?;
    let caps = Capabilities::strict(Duration::from_millis(limits.deadline_ms))
        .with_fuel(limits.fuel)
        .with_max_memory_bytes(limits.memory_mib << 20);
    let sandbox = Sandbox::new()?;
    let component = sandbox.compile(&read(&mut input, super::MAX_WASM)?)?;
    write(&mut output, b"ready")?;
    while let Ok(bytes) = read(&mut input, REQUEST) {
        let message = std::str::from_utf8(&bytes)?;
        let outcome = match serde_json::from_slice::<Value>(&bytes)?["operation"].as_str() {
            Some("check") => component.check(message, &caps).await,
            Some("adapt" | "image-ocr") => component.adapt(message, &caps).await,
            _ => anyhow::bail!("unsupported component operation"),
        };
        let result = outcome.map_err(|e| e.to_string()).and_then(|call| {
            if call.response.len() > RESPONSE {
                Err("component response too large".into())
            } else {
                Ok(call.response)
            }
        });
        write(&mut output, &serde_json::to_vec(&result)?)?;
    }
    Ok(())
}

#[derive(Debug)]
struct Process {
    child: Child,
    pipes: Option<(ChildStdin, ChildStdout)>,
}

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Process {
    fn exchange(
        &mut self,
        frames: Vec<Vec<u8>>,
        timeout: Duration,
        cancel: &Cancellation,
    ) -> Result<Vec<u8>> {
        let (mut input, mut output) = self.pipes.take().context("sandbox stopped")?;
        let (send, receive) = mpsc::sync_channel(1);
        std::thread::spawn(move || {
            let result = frames
                .iter()
                .try_for_each(|frame| write(&mut input, frame))
                .and_then(|()| read(&mut output, RESPONSE * 2 + 1024));
            let _ = send.send(((input, output), result));
        });
        let started = std::time::Instant::now();
        let (pipes, answer) = loop {
            ensure!(!cancel.cancelled(), "sandbox cancelled");
            let remaining = timeout.saturating_sub(started.elapsed());
            ensure!(!remaining.is_zero(), "sandbox deadline exceeded");
            match receive.recv_timeout(remaining.min(Duration::from_millis(20))) {
                Ok(reply) => break reply,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => anyhow::bail!("sandbox stopped"),
            }
        };
        self.pipes = Some(pipes);
        answer.context("sandbox stopped during compilation or execution")
    }

    fn start(bytes: Vec<u8>, limits: Limits, cancel: &Cancellation) -> Result<Self> {
        let mut child = Command::new(std::env::current_exe()?)
            .arg("component-host")
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let pipes = Some((
            child.stdin.take().context("stdin")?,
            child.stdout.take().context("stdout")?,
        ));
        let mut process = Self { child, pipes };
        ensure!(
            process.exchange(
                vec![serde_json::to_vec(&limits)?, bytes],
                Duration::from_secs(240),
                cancel
            )? == b"ready",
            "incompatible component"
        );
        Ok(process)
    }
}

#[derive(Default)]
struct Session {
    child: Option<Process>,
    startup_error: Option<String>,
}

impl Session {
    fn ready(&mut self, start: impl FnOnce() -> Result<Process>) -> Result<&mut Process> {
        if let Some(error) = &self.startup_error {
            anyhow::bail!("{error}");
        }
        if let Some(process) = self.child.as_mut()
            && process.child.try_wait()?.is_some()
        {
            self.child = None;
        }
        if self.child.is_none() {
            self.child =
                Some(start().inspect_err(|e| self.startup_error = Some(format!("{e:#}")))?);
        }
        self.child.as_mut().context("sandbox unavailable")
    }
}

pub(super) struct Runtime {
    bytes: Result<Vec<u8>, String>,
    process: Mutex<Session>,
    limits: Limits,
}
impl std::fmt::Debug for Runtime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Wasmtime")
    }
}

impl Runtime {
    pub(super) fn new(bytes: Result<Vec<u8>>, limits: Limits) -> Self {
        Self {
            bytes: bytes.map_err(|e| format!("{e:#}")),
            process: Mutex::default(),
            limits,
        }
    }

    pub(super) fn prepare(&self) -> Result<()> {
        self.with_process(&Cancellation::default(), |_| Ok(()))
    }

    fn with_process<T>(
        &self,
        cancel: &Cancellation,
        action: impl FnOnce(&mut Process) -> Result<T>,
    ) -> Result<T> {
        let bytes = self
            .bytes
            .as_ref()
            .map_err(|error| anyhow::anyhow!("{error}"))?;
        let mut slot = self
            .process
            .lock()
            .map_err(|_| anyhow::anyhow!("sandbox stopped"))?;
        ensure!(!cancel.cancelled(), "sandbox cancelled");
        let process = slot.ready(|| Process::start(bytes.clone(), self.limits, cancel))?;
        let result = action(process);
        if result.is_err() {
            // Dropping the child interrupts blocked pipe I/O. Keep the approved bytes for retry.
            slot.child = None;
        }
        result
    }

    fn call(&self, request: &Value, cancel: &Cancellation) -> Result<Value> {
        let bytes = serde_json::to_vec(request)?;
        ensure!(bytes.len() <= REQUEST, "sandbox request exceeds 16 MiB");
        let data = self.with_process(cancel, |process| {
            process.exchange(
                vec![bytes],
                Duration::from_millis(self.limits.deadline_ms + 1000),
                cancel,
            )
        })?;
        let response =
            serde_json::from_slice::<Result<String, String>>(&data)?.map_err(anyhow::Error::msg)?;
        Ok(serde_json::from_str(&response)?)
    }
}

impl Component for Runtime {
    fn begin_check(&self) {
        if let Ok(mut session) = self.process.lock() {
            session.startup_error = None;
        }
    }

    fn ocr_cache_dependencies(&self, cancel: &Cancellation) -> Result<Option<Value>, String> {
        self.with_process(cancel, |_| Ok(()))
            .map_err(|e| format!("{e:#}"))?;
        Ok(Some(serde_json::json!(["wasmtime", self.limits])))
    }

    fn invoke(&self, request: Value, cancel: &Cancellation) -> Result<Value, String> {
        self.call(&request, cancel).map_err(|e| format!("{e:#}"))
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn component_ocr_retries_failed_startup_once_per_check() -> Result<()> {
        let runtime = Runtime::new(
            Ok(vec![]),
            Limits {
                memory_mib: 1,
                fuel: 100,
                deadline_ms: 100,
            },
        );
        let mut attempts = 0;
        for expected in 1..=2 {
            runtime.begin_check();
            let mut session = runtime
                .process
                .lock()
                .map_err(|_| anyhow::anyhow!("mutex poisoned"))?;
            for _ in 0..3 {
                assert!(
                    session
                        .ready(|| {
                            attempts += 1;
                            anyhow::bail!("failed compilation")
                        })
                        .is_err()
                );
            }
            assert_eq!(attempts, expected);
        }
        Ok(())
    }

    #[test]
    fn component_ocr_discards_a_blocked_child_on_cancellation_or_timeout() -> Result<()> {
        let runtime = Runtime::new(
            Ok(vec![42]),
            Limits {
                memory_mib: 1,
                fuel: 100,
                deadline_ms: 100,
            },
        );
        for interrupt in [true, false] {
            let mut child = Command::new("sleep")
                .arg("10")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()?;
            let pipes = Some((
                child.stdin.take().context("stdin")?,
                child.stdout.take().context("stdout")?,
            ));
            runtime
                .process
                .lock()
                .map_err(|_| anyhow::anyhow!("mutex poisoned"))?
                .child = Some(Process { child, pipes });
            let cancel = Cancellation::default();
            let error = runtime
                .with_process(&cancel, |process| {
                    if interrupt {
                        let signal = cancel.clone();
                        std::thread::spawn(move || {
                            std::thread::sleep(Duration::from_millis(30));
                            signal.cancel();
                        });
                    }
                    process.exchange(
                        vec![vec![1]],
                        if interrupt {
                            Duration::from_secs(3)
                        } else {
                            Duration::from_millis(50)
                        },
                        &cancel,
                    )
                })
                .err()
                .context("blocked call succeeded")?;
            assert!(
                error
                    .to_string()
                    .contains(if interrupt { "cancelled" } else { "deadline" })
            );
            assert!(
                runtime
                    .process
                    .lock()
                    .is_ok_and(|slot| slot.child.is_none())
            );
            assert_eq!(runtime.bytes.as_deref(), Ok([42].as_slice()));
        }
        Ok(())
    }
}
