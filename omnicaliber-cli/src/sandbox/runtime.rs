//! The CLI supervises compilation and calls in a copy of itself. Only portable
//! bytes cross the pipe. Compiled code lives for one lint invocation.
use super::Limits;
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
    fn exchange(&mut self, frames: Vec<Vec<u8>>, timeout: Duration) -> Result<Vec<u8>> {
        let (mut input, mut output) = self.pipes.take().context("sandbox stopped")?;
        let (send, receive) = mpsc::sync_channel(1);
        std::thread::spawn(move || {
            let result = frames
                .iter()
                .try_for_each(|frame| write(&mut input, frame))
                .and_then(|()| read(&mut output, RESPONSE * 2 + 1024));
            let _ = send.send(((input, output), result));
        });
        let Ok((pipes, answer)) = receive.recv_timeout(timeout) else {
            let _ = self.child.kill();
            anyhow::bail!("sandbox deadline exceeded");
        };
        self.pipes = Some(pipes);
        answer.context("sandbox stopped during compilation or execution")
    }

    fn start(bytes: Vec<u8>, limits: Limits) -> Result<Self> {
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
                Duration::from_secs(240)
            )? == b"ready",
            "incompatible component"
        );
        Ok(process)
    }
}

enum State {
    Pending(Vec<u8>),
    Ready(Process),
    Failed(String),
}

pub(super) struct Runtime {
    state: Mutex<State>,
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
            state: Mutex::new(
                bytes.map_or_else(|e| State::Failed(format!("{e:#}")), State::Pending),
            ),
            limits,
        }
    }

    pub(super) fn prepare(&self) -> Result<()> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| anyhow::anyhow!("sandbox stopped"))?;
        if let State::Pending(bytes) = &mut *state {
            *state = Process::start(std::mem::take(bytes), self.limits)
                .map_or_else(|e| State::Failed(format!("{e:#}")), State::Ready);
        }
        if let State::Failed(error) = &*state {
            anyhow::bail!("{error}");
        }
        Ok(())
    }

    fn call(&self, request: &Value) -> Result<Value> {
        let bytes = serde_json::to_vec(request)?;
        ensure!(bytes.len() <= REQUEST, "sandbox request exceeds 16 MiB");
        self.prepare()?;
        let mut state = self
            .state
            .lock()
            .map_err(|_| anyhow::anyhow!("sandbox stopped"))?;
        let State::Ready(process) = &mut *state else {
            anyhow::bail!("sandbox unavailable")
        };
        let data = process.exchange(
            vec![bytes],
            Duration::from_millis(self.limits.deadline_ms + 1000),
        )?;
        let response =
            serde_json::from_slice::<Result<String, String>>(&data)?.map_err(anyhow::Error::msg)?;
        Ok(serde_json::from_str(&response)?)
    }
}

impl Component for Runtime {
    fn invoke(&self, request: Value) -> Result<Value, String> {
        self.call(&request).map_err(|e| format!("{e:#}"))
    }
}
