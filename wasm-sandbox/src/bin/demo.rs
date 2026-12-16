//! Runnable example for the ADR 0010 sandboxed plugin tier.
//!
//! Build the guest first (`./build-guest.sh`), then `cargo run --release`. The
//! demo verifies the supply-chain checksum, proves the sandboxed guest produces
//! the same protocol-2 output as the trusted process worker, exercises the
//! deny-by-default capability bounds, and reports cold-start and warm-execution
//! timings for both tiers.

use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use omnicaliber_wasm_sandbox::harness;
use omnicaliber_wasm_sandbox::{CallError, Capabilities, LoadedPlugin, Sandbox};

const PROSE: &str = "Café & tea";
const NOTES: &str = "meta: ignored\ntext: Café & tea\n";
const SAMPLES: usize = 25;

#[tokio::main]
async fn main() -> Result<()> {
    if !harness::guest_available() {
        bail!(
            "guest component not built. Run ./build-guest.sh first (needs: uv tool install componentize-py)."
        );
    }

    println!("== Supply chain (ADR 0010) ==");
    let manifest = harness::load_manifest()?;
    let component = harness::verify_supply_chain(&manifest)?;
    println!(
        "version {} pinned; content checksum verified for {}",
        manifest.version,
        component.display()
    );

    let sandbox = Sandbox::new()?;
    let plugin = sandbox.load(&component)?;
    println!(
        "cold start: compiled component in {:?}\n",
        plugin.compile_time()
    );

    // Runtime bounds come from the manifest's capability block, which also
    // refuses any ambient authority the tier does not offer (ADR 0010).
    let caps = manifest.capabilities()?;
    println!(
        "== Capabilities (from manifest) ==\n  memory {} bytes, fuel {:?}, deadline {:?}\n",
        caps.max_memory_bytes, caps.fuel, caps.deadline
    );

    parity(&plugin, &caps).await?;
    capability_bounds(&plugin).await?;
    fuel_cost(&plugin).await?;
    timings(&plugin, &caps).await?;

    Ok(())
}

/// Report the deterministic fuel a normal check consumes, so the fuel budget
/// can be set from a measurement rather than a guess (resolves the study's
/// epoch-versus-fuel caveat with a primary number).
async fn fuel_cost(plugin: &LoadedPlugin) -> Result<()> {
    println!("== Deterministic cost (fuel) ==");
    let caps = Capabilities::strict(Duration::from_secs(5)).with_fuel(u64::MAX);
    let request = harness::phrase_check_request(PROSE, PROSE);
    let outcome = plugin.check(&request, &caps).await?;
    match outcome.fuel_consumed {
        Some(fuel) => println!("  check consumed {fuel} fuel units (instantiate + run)\n"),
        None => println!("  no fuel budget was set\n"),
    }
    Ok(())
}

/// Prove the sandboxed guest returns the same JSON as the trusted process worker.
async fn parity(plugin: &LoadedPlugin, caps: &Capabilities) -> Result<()> {
    println!("== Parity with trusted process workers ==");

    let check_request = harness::phrase_check_request(PROSE, PROSE);
    let wasm_check = plugin.check(&check_request, caps).await?;
    let process_check = harness::run_process_worker("rule.py", &check_request).await?;
    report_parity("check (phrase rule)", &wasm_check.response, &process_check)?;

    let adapt_request = harness::adapt_request(NOTES);
    let wasm_adapt = plugin.adapt(&adapt_request, caps).await?;
    let process_adapt = harness::run_process_worker("adapter.py", &adapt_request).await?;
    report_parity(
        "adapt (.notes adapter)",
        &wasm_adapt.response,
        &process_adapt,
    )?;

    println!();
    Ok(())
}

fn report_parity(label: &str, wasm: &str, process: &str) -> Result<()> {
    if harness::json_eq(wasm, process)? {
        println!("  {label}: EQUAL -> {wasm}");
        Ok(())
    } else {
        println!("  {label}: MISMATCH\n    wasm:    {wasm}\n    process: {process}");
        bail!("{label} parity mismatch")
    }
}

/// Exercise each deny-by-default bound and confirm the guest cannot escape it.
async fn capability_bounds(plugin: &LoadedPlugin) -> Result<()> {
    println!("== Capability bounds (deny-by-default) ==");

    expect_failure(
        plugin,
        "filesystem read (/etc/passwd)",
        &harness::stress_request("filesystem"),
        Capabilities::strict(Duration::from_secs(5)),
    )
    .await;
    expect_failure(
        plugin,
        "network connect",
        &harness::stress_request("network"),
        Capabilities::strict(Duration::from_secs(5)),
    )
    .await;
    expect_failure(
        plugin,
        "infinite loop vs 150ms deadline (epoch)",
        &harness::stress_request("cpu"),
        Capabilities::strict(Duration::from_millis(150)),
    )
    .await;
    expect_failure(
        plugin,
        "infinite loop vs fuel budget",
        &harness::stress_request("cpu"),
        Capabilities::strict(Duration::from_secs(30)).with_fuel(50_000_000),
    )
    .await;
    expect_failure(
        plugin,
        "runaway allocation vs 64MiB memory cap",
        &harness::stress_request("memory"),
        Capabilities::strict(Duration::from_secs(30)).with_max_memory_bytes(64 * 1024 * 1024),
    )
    .await;

    println!();
    Ok(())
}

async fn expect_failure(plugin: &LoadedPlugin, label: &str, request: &str, caps: Capabilities) {
    match plugin.check(request, &caps).await {
        Ok(outcome) => println!("  {label}: UNEXPECTED SUCCESS -> {}", outcome.response),
        Err(error) => {
            let kind = match &error {
                CallError::Guest(_) => "denied (guest error)",
                CallError::OutOfFuel => "trapped (out of fuel)",
                CallError::DeadlineExceeded => "trapped (deadline)",
                CallError::Trap(_) => "trapped",
            };
            println!("  {label}: blocked -> {kind}");
        }
    }
}

/// Report cold-start and warm-execution timings for both tiers.
async fn timings(plugin: &LoadedPlugin, caps: &Capabilities) -> Result<()> {
    println!("== Timings: sandboxed Wasm vs trusted process ({SAMPLES} samples) ==");

    let check_request = harness::phrase_check_request(PROSE, PROSE);
    let adapt_request = harness::adapt_request(NOTES);

    for (label, request, is_check) in [
        ("check (phrase rule)", &check_request, true),
        ("adapt (.notes)", &adapt_request, false),
    ] {
        let mut wasm = Vec::with_capacity(SAMPLES);
        for _ in 0..SAMPLES {
            let started = Instant::now();
            if is_check {
                plugin.check(request, caps).await?;
            } else {
                plugin.adapt(request, caps).await?;
            }
            wasm.push(started.elapsed());
        }

        let script = if is_check { "rule.py" } else { "adapter.py" };
        let mut process = Vec::with_capacity(SAMPLES);
        for _ in 0..SAMPLES {
            let started = Instant::now();
            harness::run_process_worker(script, request).await?;
            process.push(started.elapsed());
        }

        println!(
            "  {label}\n    wasm (warm instantiate+call): p50={:?} p95={:?}\n    process (cold spawn):         p50={:?} p95={:?}",
            percentile(&mut wasm, 50),
            percentile(&mut wasm, 95),
            percentile(&mut process, 50),
            percentile(&mut process, 95),
        );
    }
    println!(
        "\n  Wasm cold start (one-time compile): {:?}",
        plugin.compile_time()
    );
    Ok(())
}

fn percentile(samples: &mut [Duration], pct: usize) -> Duration {
    samples.sort_unstable();
    let index = (samples.len() * pct / 100).min(samples.len() - 1);
    samples[index]
}
