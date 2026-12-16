//! Shared helpers for the demo and tests: protocol-2 request builders, the
//! trusted process-worker runner used as the parity and timing baseline, and
//! the supply-chain checksum enforcement from ADR 0010.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;

use anyhow::{Context, Result, bail};
use serde::Deserialize;
use sha2::{Digest, Sha256};

/// The repository root, derived from this crate's location at build time.
#[must_use]
pub fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_default()
}

/// Path to the built guest component.
#[must_use]
pub fn guest_wasm_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("guest/guest.wasm")
}

/// Whether the guest component has been built (`./build-guest.sh`).
#[must_use]
pub fn guest_available() -> bool {
    guest_wasm_path().is_file()
}

/// The lowercase hex SHA-256 of the given bytes.
#[must_use]
pub fn sha256_hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    Sha256::digest(bytes)
        .iter()
        .fold(String::with_capacity(64), |mut hex, byte| {
            let _ = write!(hex, "{byte:02x}");
            hex
        })
}

/// A protocol-2 `check` request for the phrase rule over the given prose.
#[must_use]
pub fn phrase_check_request(text: &str, phrase: &str) -> String {
    check_request(text, &serde_json::json!({"phrase": phrase}))
}

/// A phrase-rule `check` request whose findings carry a safe replacement fix.
#[must_use]
pub fn phrase_fix_request(text: &str, phrase: &str, replacement: &str) -> String {
    check_request(
        text,
        &serde_json::json!({"phrase": phrase, "replacement": replacement}),
    )
}

fn check_request(text: &str, options: &serde_json::Value) -> String {
    let words = text.split_whitespace().count();
    serde_json::json!({
        "protocol": 2,
        "request": 1,
        "operation": "check",
        "root": "/project",
        "checks": [{"export": "avoid", "options": options}],
        "prose": {"text": text, "words": words},
        "snapshot": {"digest": sha256_hex(text.as_bytes()), "byte_length": text.len()},
    })
    .to_string()
}

/// A protocol-2 `adapt` request for the `.notes` adapter over a source document.
#[must_use]
pub fn adapt_request(source: &str) -> String {
    serde_json::json!({
        "protocol": 2,
        "request": 1,
        "operation": "adapt",
        "export": "text",
        "options": {},
        "source": source,
        "snapshot": {"digest": sha256_hex(source.as_bytes()), "byte_length": source.len()},
    })
    .to_string()
}

/// A protocol-2 `check` request carrying a test-only `stress` directive that
/// drives one capability bound in the guest.
#[must_use]
pub fn stress_request(stress: &str) -> String {
    serde_json::json!({
        "protocol": 2,
        "request": 1,
        "operation": "check",
        "root": "/project",
        "checks": [{"export": "avoid", "options": {"phrase": "unused"}}],
        "prose": {"text": "unused", "words": 1},
        "snapshot": {"digest": sha256_hex(b"unused"), "byte_length": 6},
        "stress": stress,
    })
    .to_string()
}

/// Run a trusted process worker (`examples/plugins/<script>`) over a request,
/// returning its protocol-2 JSON response. This is the baseline the sandboxed
/// tier is measured and compared against.
///
/// # Errors
/// Returns an error on a timeout, process failure, I/O error or invalid JSON response.
pub async fn run_process_worker(script: &str, request: &str) -> Result<String> {
    let mut command = Command::new("python3");
    command.arg(repo_root().join("examples/plugins").join(script));
    run_worker(&mut command, script, request, Duration::from_secs(10)).await
}

async fn run_worker(
    command: &mut Command,
    script: &str,
    request: &str,
    deadline: Duration,
) -> Result<String> {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .with_context(|| format!("spawning {script}"))?;
    let mut stdin = child.stdin.take().context("worker stdin")?;
    let mut stdout = child.stdout.take().context("worker stdout")?;
    let mut stderr = child.stderr.take().context("worker stderr")?;
    let mut response = Vec::new();
    let mut errors = Vec::new();
    let exchange = async {
        let send = async move {
            let result = stdin.write_all(request.as_bytes()).await;
            drop(stdin);
            result
        };
        tokio::try_join!(
            send,
            stdout.read_to_end(&mut response),
            stderr.read_to_end(&mut errors),
            child.wait()
        )
    };
    let Ok(result) = tokio::time::timeout(deadline, exchange).await else {
        child
            .kill()
            .await
            .with_context(|| format!("stopping {script} after timeout"))?;
        bail!("{script} exceeded its {deadline:?} deadline");
    };
    let ((), _, _, status) = result.with_context(|| format!("running {script}"))?;
    if !status.success() {
        bail!(
            "{script} exited {:?}: {}",
            status.code(),
            String::from_utf8_lossy(&errors)
        );
    }
    normalize_response(script, &response)
}

// The two process workers have separate IDs. The component exports both.
fn normalize_response(script: &str, response: &[u8]) -> Result<String> {
    let expected = match script {
        "rule.py" => "phrases",
        "adapter.py" => "notes",
        _ => bail!("unknown reference worker {script}"),
    };
    let mut answer: serde_json::Value = serde_json::from_slice(response)?;
    let id = answer.get_mut("id").context("missing worker response ID")?;
    if id.as_str() != Some(expected) {
        bail!("{script} returned ID {id}, expected {expected}");
    }
    *id = serde_json::json!("notes-phrases");
    Ok(answer.to_string())
}

/// Whether two protocol-2 JSON responses are semantically equal (field order
/// and whitespace independent).
///
/// # Errors
/// Returns an error if either string is not valid JSON.
pub fn json_eq(left: &str, right: &str) -> Result<bool> {
    let left: serde_json::Value = serde_json::from_str(left).context("left JSON")?;
    let right: serde_json::Value = serde_json::from_str(right).context("right JSON")?;
    Ok(left == right)
}

/// The capability manifest a sandboxed plugin ships (ADR 0010). The host reads
/// it to derive the runtime bounds and to refuse a plugin that asks for an
/// ambient capability the tier does not offer.
#[derive(Debug, Deserialize)]
pub struct Manifest {
    /// Exact release version the policy pins.
    pub version: String,
    /// Artifact location and the checksum lock the host verifies.
    pub artifact: Artifact,
    /// Declared capability bounds the host enforces at runtime.
    pub capabilities: ManifestCapabilities,
}

/// The artifact section of a [`Manifest`].
#[derive(Debug, Deserialize)]
pub struct Artifact {
    /// Component file path, relative to the manifest.
    pub path: String,
    /// File holding the pinned lowercase hex SHA-256 of the component.
    pub checksum_lock: String,
}

/// The `capabilities` block of a [`Manifest`]. The three ambient-authority
/// flags must be `false`: the tier provides no mechanism to grant them, so a
/// manifest that sets one is rejected rather than silently ignored.
#[derive(Debug, Deserialize)]
pub struct ManifestCapabilities {
    /// Must be `false`; no directory is ever preopened.
    pub filesystem: bool,
    /// Must be `false`; no socket access is ever granted.
    pub network: bool,
    /// Must be `false`; no environment is ever inherited.
    pub environment: bool,
    /// Linear-memory bound, in bytes.
    pub max_memory_bytes: usize,
    /// Optional deterministic fuel budget.
    pub fuel: Option<u64>,
    /// Per-call wall-clock deadline, in milliseconds.
    pub deadline_ms: u64,
}

impl Manifest {
    /// Derive the runtime [`Capabilities`](crate::Capabilities) the host grants,
    /// enforcing that the manifest requests no ambient authority.
    ///
    /// # Errors
    /// Returns an error if the manifest asks for filesystem, network, or
    /// environment access, which this tier does not offer.
    pub fn capabilities(&self) -> Result<crate::Capabilities> {
        let caps = &self.capabilities;
        if caps.filesystem || caps.network || caps.environment {
            bail!(
                "manifest requests ambient authority (filesystem={}, network={}, environment={}); the sandboxed tier grants none",
                caps.filesystem,
                caps.network,
                caps.environment
            );
        }
        Ok(crate::Capabilities {
            max_memory_bytes: caps.max_memory_bytes,
            fuel: caps.fuel,
            deadline: std::time::Duration::from_millis(caps.deadline_ms),
        })
    }
}

/// Load the guest manifest from `guest/manifest.json`.
///
/// # Errors
/// Returns an error if the manifest cannot be read or parsed.
pub fn load_manifest() -> Result<Manifest> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("guest/manifest.json");
    let text =
        std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    serde_json::from_str(&text).with_context(|| format!("parsing {}", path.display()))
}

/// Enforce the supply-chain posture before trusting a component: the pinned
/// version plus a content checksum (ADR 0010). A version pin alone checks
/// metadata; this re-hashes the bytes and refuses a mismatch.
///
/// Returns the verified component path.
///
/// # Errors
/// Returns an error if the lock is missing or the checksum does not match.
pub fn verify_supply_chain(manifest: &Manifest) -> Result<PathBuf> {
    let guest_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("guest");
    let component = guest_dir.join(&manifest.artifact.path);
    let lock = guest_dir.join(&manifest.artifact.checksum_lock);

    let expected = std::fs::read_to_string(&lock)
        .with_context(|| format!("reading checksum lock {}", lock.display()))?
        .trim()
        .to_owned();
    let bytes =
        std::fs::read(&component).with_context(|| format!("reading {}", component.display()))?;
    let actual = sha256_hex(&bytes);
    if actual != expected {
        bail!(
            "component checksum mismatch for version {}: manifest pins {expected}, bytes hash to {actual}",
            manifest.version
        );
    }
    Ok(component)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parity_rejects_invalid_worker_ids() {
        for response in ["{}", r#"{"id":null}"#, r#"{"id":"notes"}"#] {
            assert!(normalize_response("rule.py", response.as_bytes()).is_err());
        }
        assert!(normalize_response("adapter.py", br#"{"id":"phrases"}"#).is_err());
    }

    #[tokio::test]
    async fn stalled_worker_fails_by_name() {
        let mut command = Command::new("python3");
        command.args(["-c", "import time; time.sleep(30)"]);
        let error = run_worker(&mut command, "slow.py", "", Duration::from_millis(100))
            .await
            .unwrap_err();
        assert!(error.to_string().contains("slow.py exceeded"));
    }
}
