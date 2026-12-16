//! Integration tests for the ADR 0010 sandboxed plugin tier.
//!
//! Run `./build-guest.sh` first. Local tests skip guest calls without the artifact.

use std::sync::LazyLock;
use std::time::Duration;

use omnicaliber_wasm_sandbox::{CallError, Capabilities, LoadedPlugin, Sandbox, harness};

const PROSE: &str = "Café & tea";
const NOTES: &str = "meta: ignored\ntext: Café & tea\n";

// Keep the epoch ticker alive with the compiled component. Each call still
// gets a fresh store and guest instance.
static GUEST: LazyLock<Option<(Sandbox, LoadedPlugin)>> = LazyLock::new(|| {
    if !harness::guest_available() {
        eprintln!("skipping: guest not built (run ./build-guest.sh)");
        return None;
    }
    let sandbox = Sandbox::new().expect("engine");
    let plugin = sandbox
        .load(&harness::guest_wasm_path())
        .expect("compile guest");
    Some((sandbox, plugin))
});

fn strict() -> Capabilities {
    Capabilities::strict(Duration::from_secs(5))
}

#[tokio::test]
async fn parity_with_process_workers() {
    let Some((_, plugin)) = GUEST.as_ref() else {
        return;
    };

    for check_request in [
        harness::phrase_check_request(PROSE, PROSE),
        harness::phrase_fix_request(PROSE, PROSE, "Replacement"),
    ] {
        let wasm = plugin
            .check(&check_request, &strict())
            .await
            .expect("check");
        let process = harness::run_process_worker("rule.py", &check_request)
            .await
            .expect("process rule");
        assert!(
            harness::json_eq(&wasm.response, &process).expect("json"),
            "check parity:\n  wasm:    {}\n  process: {process}",
            wasm.response
        );
    }

    let adapt_request = harness::adapt_request(NOTES);
    let wasm = plugin
        .adapt(&adapt_request, &strict())
        .await
        .expect("adapt");
    let process = harness::run_process_worker("adapter.py", &adapt_request)
        .await
        .expect("process adapter");
    assert!(
        harness::json_eq(&wasm.response, &process).expect("json"),
        "adapt parity:\n  wasm:    {}\n  process: {process}",
        wasm.response
    );
}

#[tokio::test]
async fn denies_filesystem_access() {
    let Some((_, plugin)) = GUEST.as_ref() else {
        return;
    };
    let result = plugin
        .check(&harness::stress_request("filesystem"), &strict())
        .await;
    assert!(
        matches!(result, Err(CallError::Guest(_))),
        "filesystem open should fail with no preopened directory, got {result:?}"
    );
}

#[tokio::test]
async fn denies_network_access() {
    let Some((_, plugin)) = GUEST.as_ref() else {
        return;
    };
    let result = plugin
        .check(&harness::stress_request("network"), &strict())
        .await;
    assert!(
        matches!(result, Err(CallError::Guest(_))),
        "socket connect should fail with WASI sockets denied, got {result:?}"
    );
}

#[tokio::test]
async fn bounds_cpu_with_epoch_deadline() {
    let Some((_, plugin)) = GUEST.as_ref() else {
        return;
    };
    let caps = Capabilities::strict(Duration::from_millis(150));
    let result = plugin.check(&harness::stress_request("cpu"), &caps).await;
    assert!(
        matches!(result, Err(CallError::DeadlineExceeded)),
        "infinite loop should trap on the epoch deadline, got {result:?}"
    );
}

#[tokio::test]
async fn bounds_cpu_with_fuel() {
    let Some((_, plugin)) = GUEST.as_ref() else {
        return;
    };
    let caps = Capabilities::strict(Duration::from_secs(30)).with_fuel(50_000_000);
    let result = plugin.check(&harness::stress_request("cpu"), &caps).await;
    assert!(
        matches!(result, Err(CallError::OutOfFuel)),
        "infinite loop should trap once fuel is exhausted, got {result:?}"
    );
}

#[tokio::test]
async fn bounds_memory_with_store_limits() {
    let Some((_, plugin)) = GUEST.as_ref() else {
        return;
    };
    // Same cap for both calls, so the allocation size is the only variable and
    // StoreLimits is demonstrably the layer that bit.
    let caps = Capabilities::strict(Duration::from_secs(30));
    let control = plugin
        .check(&harness::phrase_check_request(PROSE, PROSE), &caps)
        .await;
    assert!(
        control.is_ok(),
        "a normal check fits under the cap, got {control:?}"
    );
    let result = plugin
        .check(&harness::stress_request("memory"), &caps)
        .await;
    assert!(
        matches!(result, Err(CallError::Guest(_))),
        "a runaway allocation must be denied by StoreLimits under the same cap, got {result:?}"
    );
}

/// The host awaits guest completion as a future (ADR 0008's host-side async
/// model). Prove it drives several sandboxed calls concurrently to completion.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn host_awaits_concurrent_completions() {
    let Some((_, plugin)) = GUEST.as_ref() else {
        return;
    };
    let request = harness::phrase_check_request(PROSE, PROSE);

    let mut handles = Vec::new();
    for _ in 0..8 {
        let plugin = plugin.clone();
        let request = request.clone();
        handles.push(tokio::spawn(async move {
            plugin
                .check(&request, &strict())
                .await
                .map(|outcome| outcome.response)
        }));
    }

    let reference = harness::run_process_worker("rule.py", &request)
        .await
        .expect("process rule");
    for handle in handles {
        let response = handle.await.expect("join").expect("check");
        assert!(harness::json_eq(&response, &reference).expect("json"));
    }
}

/// A call that exceeds its deadline resolves the host future with a trap rather
/// than blocking it forever, so cancellation-by-deadline is observable.
#[tokio::test]
async fn deadline_resolves_the_future() {
    let Some((_, plugin)) = GUEST.as_ref() else {
        return;
    };
    let caps = Capabilities::strict(Duration::from_millis(100));
    let result = plugin.check(&harness::stress_request("cpu"), &caps).await;
    assert!(
        matches!(result, Err(CallError::DeadlineExceeded)),
        "got {result:?}"
    );
}

#[test]
fn checksum_is_stable_hex() {
    let digest = harness::sha256_hex(b"omnicaliber");
    assert_eq!(digest.len(), 64);
    assert!(digest.chars().all(|c| c.is_ascii_hexdigit()));
}
