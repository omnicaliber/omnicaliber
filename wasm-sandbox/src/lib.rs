//! A capability-sandboxed WebAssembly plugin tier for omnicaliber.
//!
//! This crate implements the tier described in [ADR 0010]. It runs a protocol-2
//! rule or adapter as a WebAssembly component under Wasmtime, with capabilities
//! granted **deny-by-default**:
//!
//! * **No filesystem.** The host builds an empty WASI context with no preopened
//!   directories, so any `open` the guest attempts fails.
//! * **No network.** Wasmtime's WASI socket address checks and name lookup
//!   default to deny, so a connect or resolve fails and a guest cannot open a
//!   socket of its own.
//! * **No environment.** No variables or arguments are inherited.
//! * **Bounded CPU.** Either a deterministic fuel budget or a wall-clock epoch
//!   deadline (or both) traps a guest that runs too long.
//! * **Bounded memory.** A store resource limiter caps the linear memory a
//!   guest may grow.
//!
//! The only authority a guest receives is whatever the host adds to the
//! component linker. The [WIT world](../wit/world.wit) exports `worker` and
//! imports nothing of its own, so a guest cannot even name a host capability
//! the contract does not grant. Payloads stay protocol-2 JSON, identical to the
//! bytes a trusted process worker exchanges today (ADR 0008, ADR 0009).
//!
//! # Async completion across the boundary
//!
//! The public call methods are `async`. Each runs the (synchronous) Wasmtime
//! instantiate-and-call on a blocking task, so the host's async runtime awaits
//! the guest's completion the same way the process-worker host awaits a child
//! exit (ADR 0008). The guest may itself await async work internally (the
//! Python guest runs an `asyncio` coroutine); the host observes only the
//! completed protocol-2 response.
//!
//! [ADR 0010]: ../../docs/decisions/0010-sandboxed-plugin-tier.md

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use wasmtime::component::{Component, Linker, ResourceTable};
use wasmtime::{Config, Engine, ResourceLimiter, Store, Trap};
use wasmtime_wasi::{WasiCtx, WasiCtxBuilder, WasiCtxView, WasiView};

pub mod harness;

// The generated bindings are public items the macro cannot document; contain
// the allow to the generated module rather than relaxing the whole crate.
#[allow(missing_docs)]
mod bindings {
    wasmtime::component::bindgen!({
        path: "wit",
        world: "plugin",
    });
}
use bindings::Plugin;

/// The epoch ticker advances the engine epoch once per millisecond, so a
/// per-call deadline expressed in milliseconds maps to a whole number of ticks.
const EPOCH_TICK: Duration = Duration::from_millis(1);

/// Capabilities granted to a single sandboxed call.
///
/// Every field is a *bound*, never a grant of ambient authority: there is no
/// option here that hands a guest a directory, a socket, or an environment
/// variable, because the tier never offers those. Construct with
/// [`Capabilities::strict`] and widen only what a measurement requires.
#[derive(Debug, Clone, Copy)]
pub struct Capabilities {
    /// Maximum linear memory, in bytes, the guest may grow to.
    pub max_memory_bytes: usize,
    /// Deterministic CPU budget in Wasmtime fuel units. `None` leaves fuel
    /// effectively unmetered and relies on [`Capabilities::deadline`] alone.
    pub fuel: Option<u64>,
    /// Wall-clock deadline for the call, enforced by epoch interruption.
    pub deadline: Duration,
}

impl Capabilities {
    /// A strict default: 256 MiB of memory, no fuel cap, and the supplied
    /// wall-clock deadline. CPython-in-Wasm needs tens of megabytes just to
    /// start, so 256 MiB leaves headroom for a real workload while still
    /// trapping a runaway allocation.
    #[must_use]
    pub fn strict(deadline: Duration) -> Self {
        Self {
            max_memory_bytes: 256 * 1024 * 1024,
            fuel: None,
            deadline,
        }
    }

    /// Return a copy with a deterministic fuel budget applied.
    #[must_use]
    pub fn with_fuel(mut self, fuel: u64) -> Self {
        self.fuel = Some(fuel);
        self
    }

    /// Return a copy with the memory bound replaced.
    #[must_use]
    pub fn with_max_memory_bytes(mut self, bytes: usize) -> Self {
        self.max_memory_bytes = bytes;
        self
    }
}

/// Host state for one guest store. The guest sees only the empty WASI context
/// and whatever the linker exposes; `limits` enforces the memory bound.
struct HostState {
    table: ResourceTable,
    wasi: WasiCtx,
    limits: Budget,
}

// A component can instantiate several core modules. Charge their combined
// growth against one budget, including each memory's initial allocation.
struct Budget(usize);

impl ResourceLimiter for Budget {
    fn memory_growing(
        &mut self,
        current: usize,
        desired: usize,
        maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        let growth = desired.saturating_sub(current);
        if maximum.is_some_and(|max| desired > max) || growth > self.0 {
            return Ok(false);
        }
        self.0 -= growth;
        Ok(true)
    }
    fn table_growing(
        &mut self,
        _: usize,
        desired: usize,
        maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        Ok(desired <= 100_000 && maximum.is_none_or(|max| desired <= max))
    }
    fn memories(&self) -> usize {
        8
    }
    fn tables(&self) -> usize {
        16
    }
    fn instances(&self) -> usize {
        128
    }
}

impl WasiView for HostState {
    fn ctx(&mut self) -> WasiCtxView<'_> {
        WasiCtxView {
            ctx: &mut self.wasi,
            table: &mut self.table,
        }
    }
}

/// A shared Wasmtime engine plus the background epoch ticker that drives
/// per-call deadlines. Compiling a component is expensive; instantiating one is
/// cheap, so a single `Sandbox` compiles each guest once and instantiates a
/// fresh store per call, mirroring the one-shot lifecycle of a process worker.
pub struct Sandbox {
    engine: Engine,
    ticker_stop: Arc<AtomicBool>,
    ticker: Option<JoinHandle<()>>,
}

impl Sandbox {
    /// Build an engine configured for the component model, fuel metering, and
    /// epoch interruption, and start the epoch ticker.
    ///
    /// # Errors
    /// Returns an error if the engine cannot be constructed.
    pub fn new() -> Result<Self> {
        let mut config = Config::new();
        config.wasm_component_model(true);
        config.cranelift_opt_level(wasmtime::OptLevel::None);
        config.consume_fuel(true);
        config.epoch_interruption(true);
        let engine =
            Engine::new(&config).map_err(|error| anyhow::anyhow!("building engine: {error}"))?;

        let ticker_stop = Arc::new(AtomicBool::new(false));
        let ticker = {
            let engine = engine.clone();
            let stop = Arc::clone(&ticker_stop);
            std::thread::spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    std::thread::sleep(EPOCH_TICK);
                    engine.increment_epoch();
                }
            })
        };

        Ok(Self {
            engine,
            ticker_stop,
            ticker: Some(ticker),
        })
    }

    /// Compile a guest component from a `.wasm` file, timing the compile.
    ///
    /// The returned [`LoadedPlugin`] holds the compiled artifact; its per-call
    /// cost is instantiation plus execution, not compilation. The compile time
    /// is the cold-start cost reported by the benchmark.
    ///
    /// # Errors
    /// Returns an error if the file cannot be read or compiled.
    pub fn load(&self, wasm_path: &Path) -> Result<LoadedPlugin> {
        self.compile(&std::fs::read(wasm_path)?)
    }

    /// Compile the exact portable bytes verified by the caller.
    ///
    /// # Errors
    /// Rejects malformed components and incompatible worker worlds.
    pub fn compile(&self, bytes: &[u8]) -> Result<LoadedPlugin> {
        let started = Instant::now();
        let component = Component::from_binary(&self.engine, bytes)
            .map_err(|error| anyhow::anyhow!("compiling component: {error}"))?;
        let mut linker = Linker::<HostState>::new(&self.engine);
        wasmtime_wasi::p2::add_to_linker_sync(&mut linker).map_err(|e| anyhow::anyhow!("{e}"))?;
        let pre = linker
            .instantiate_pre(&component)
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        bindings::PluginPre::new(pre).map_err(|e| anyhow::anyhow!("incompatible worker: {e}"))?;
        Ok(LoadedPlugin {
            engine: self.engine.clone(),
            component,
            compile_time: started.elapsed(),
        })
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        self.ticker_stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.ticker.take() {
            let _ = handle.join();
        }
    }
}

/// A compiled guest component ready to instantiate.
#[derive(Clone)]
pub struct LoadedPlugin {
    engine: Engine,
    component: Component,
    compile_time: Duration,
}

/// Which protocol-2 export to invoke.
#[derive(Debug, Clone, Copy)]
enum Operation {
    Check,
    Adapt,
}

/// The classified outcome of a failed sandboxed call.
#[derive(Debug)]
pub enum CallError {
    /// The guest returned a protocol-2 error (the inner `result` was `err`).
    /// A denied capability the guest caught, or a malformed request, lands
    /// here, exactly as a non-zero process-worker exit would.
    Guest(String),
    /// The guest exhausted its deterministic fuel budget and was trapped.
    OutOfFuel,
    /// The guest exceeded its wall-clock deadline and was trapped by epoch
    /// interruption.
    DeadlineExceeded,
    /// Any other host failure or guest trap, with the underlying message
    /// preserved (a memory-limit abort surfaces here).
    Trap(String),
}

impl std::fmt::Display for CallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Guest(message) => write!(f, "guest error: {message}"),
            Self::OutOfFuel => write!(f, "guest exceeded its CPU fuel budget"),
            Self::DeadlineExceeded => write!(f, "guest exceeded its wall-clock deadline"),
            Self::Trap(message) => write!(f, "guest trapped: {message}"),
        }
    }
}

impl std::error::Error for CallError {}

/// A successful sandboxed call and its measured cost.
#[derive(Debug, Clone)]
pub struct CallOutcome {
    /// The protocol-2 JSON response the guest produced.
    pub response: String,
    /// Fuel consumed by the call, when a fuel budget was set.
    pub fuel_consumed: Option<u64>,
    /// Time to instantiate a fresh store and component instance.
    pub instantiate_time: Duration,
    /// Time spent inside the guest call itself.
    pub execute_time: Duration,
}

impl LoadedPlugin {
    /// Cold-start cost: the time spent compiling this component.
    #[must_use]
    pub fn compile_time(&self) -> Duration {
        self.compile_time
    }

    /// Run the guest `check` export over a protocol-2 request.
    ///
    /// # Errors
    /// Returns [`CallError`] if the guest errors, traps, or exceeds a bound.
    pub async fn check(
        &self,
        request: &str,
        caps: &Capabilities,
    ) -> Result<CallOutcome, CallError> {
        self.call(Operation::Check, request, *caps).await
    }

    /// Run the guest `adapt` export over a protocol-2 request.
    ///
    /// # Errors
    /// Returns [`CallError`] if the guest errors, traps, or exceeds a bound.
    pub async fn adapt(
        &self,
        request: &str,
        caps: &Capabilities,
    ) -> Result<CallOutcome, CallError> {
        self.call(Operation::Adapt, request, *caps).await
    }

    async fn call(
        &self,
        operation: Operation,
        request: &str,
        caps: Capabilities,
    ) -> Result<CallOutcome, CallError> {
        let plugin = self.clone();
        let request = request.to_owned();
        // The host awaits the guest's completion off the async runtime's worker
        // threads; the Wasmtime call itself is synchronous (ADR 0010).
        tokio::task::spawn_blocking(move || plugin.call_blocking(operation, &request, caps))
            .await
            .map_err(|error| CallError::Trap(format!("blocking task failed: {error}")))?
    }

    fn call_blocking(
        &self,
        operation: Operation,
        request: &str,
        caps: Capabilities,
    ) -> Result<CallOutcome, CallError> {
        // Deny-by-default: an empty WASI context grants no directories, no
        // network, and no environment. The guest may still *import* WASI (its
        // language runtime needs clocks and stdio shims), but every capability
        // behind those imports is unprovisioned, so an attempt to use one fails.
        let wasi = WasiCtxBuilder::new().build();
        let limits = Budget(caps.max_memory_bytes);
        let state = HostState {
            table: ResourceTable::new(),
            wasi,
            limits,
        };

        let mut store = Store::new(&self.engine, state);
        store.limiter(|state| &mut state.limits);

        // Fuel is engine-global once enabled, so every store must set it; an
        // unmetered call gets the maximum budget and relies on the deadline.
        let fuel_budget = caps.fuel.unwrap_or(u64::MAX);
        store
            .set_fuel(fuel_budget)
            .map_err(|error| CallError::Trap(error.to_string()))?;

        // Epoch interruption traps the guest once the ticker advances past the
        // deadline. One tick is a millisecond; round up so a sub-millisecond
        // deadline still yields at least one tick of grace.
        let ticks = u64::try_from(caps.deadline.as_millis().max(1)).unwrap_or(u64::MAX);
        store.set_epoch_deadline(ticks);
        store.epoch_deadline_trap();

        let mut linker: Linker<HostState> = Linker::new(&self.engine);
        wasmtime_wasi::p2::add_to_linker_sync(&mut linker)
            .map_err(|error| CallError::Trap(error.to_string()))?;

        let instantiate_started = Instant::now();
        let plugin = Plugin::instantiate(&mut store, &self.component, &linker)
            .map_err(|error| classify(&error))?;
        let instantiate_time = instantiate_started.elapsed();

        let worker = plugin.omnicaliber_plugin_worker();
        let execute_started = Instant::now();
        let guest_result = match operation {
            Operation::Check => worker.call_check(&mut store, request),
            Operation::Adapt => worker.call_adapt(&mut store, request),
        };
        let execute_time = execute_started.elapsed();

        let response = guest_result
            .map_err(|error| classify(&error))?
            .map_err(CallError::Guest)?;

        let fuel_consumed = caps
            .fuel
            .map(|budget| budget.saturating_sub(store.get_fuel().unwrap_or(0)));

        Ok(CallOutcome {
            response,
            fuel_consumed,
            instantiate_time,
            execute_time,
        })
    }
}

/// Classify a Wasmtime error into a [`CallError`], distinguishing fuel
/// exhaustion and an epoch deadline from any other trap.
fn classify(error: &wasmtime::Error) -> CallError {
    match error.downcast_ref::<Trap>() {
        Some(Trap::OutOfFuel) => CallError::OutOfFuel,
        Some(Trap::Interrupt) => CallError::DeadlineExceeded,
        _ => CallError::Trap(format!("{error:?}")),
    }
}

/// The lowercase hex SHA-256 of a component file, for the supply-chain content
/// checksum a sandboxed plugin manifest pins (ADR 0010). A version pin checks
/// metadata; this checks the bytes.
///
/// # Errors
/// Returns an error if the file cannot be read.
pub fn content_checksum(wasm_path: &Path) -> Result<String> {
    let bytes = std::fs::read(wasm_path)
        .with_context(|| format!("reading {} for checksum", wasm_path.display()))?;
    Ok(harness::sha256_hex(&bytes))
}
