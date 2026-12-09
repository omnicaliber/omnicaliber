//! Offline record/replay of model decisions for rule tests (ADR 0013).
//!
//! A rule may issue a non-deterministic, paid model decision; testing it against
//! the live provider would be flaky, slow, offline-broken, and billed every run.
//! A cassette records each decision response keyed on the full request and
//! replays it thereafter. It reuses the `decision-cache-v1` key the persistent
//! [`crate::decision_cache`] uses, so a recording made by the host replays
//! identically and survives a future move to a host-mediated provider callback.
//!
//! # Example: record once, then replay in a rule test
//!
//! Record against the provider once and commit the tape beside the test. Later
//! runs replay it offline: a recorded request never reaches the transport, and an
//! unrecorded one fails instead of calling the provider. Here a stub transport
//! stands in for the provider while recording.
//!
//! ```
//! use std::{collections::BTreeMap, sync::Arc};
//!
//! use omnicaliber_core::decision_cassette::Cassette;
//! use omnicaliber_core::decisions::{
//!     DecisionOutcome, NoulQuestion, OpenRouter, OpenRouterConfig,
//!     transport::{DecisionResponse, DecisionTransport, TransportFuture},
//! };
//!
//! /// Answers every question with 0.9, as a live provider would while recording.
//! struct Provider;
//! impl DecisionTransport for Provider {
//!     fn post(&self, _body: serde_json::Value) -> TransportFuture<'_> {
//!         Box::pin(async {
//!             let body = br#"{"answers":{"hedged":{"type":"noul","noul":0.9}}}"#.to_vec();
//!             Ok(DecisionResponse {
//!                 status: 200,
//!                 retry_after: None,
//!                 body: Box::pin(async { Some(body) }),
//!             })
//!         })
//!     }
//! }
//!
//! /// Fails every request, so a replayed answer cannot have come from it.
//! struct Offline;
//! impl DecisionTransport for Offline {
//!     fn post(&self, _body: serde_json::Value) -> TransportFuture<'_> {
//!         Box::pin(async { Err("offline".to_owned()) })
//!     }
//! }
//!
//! /// Recording and replay keys include this identity, so both clients share it.
//! fn client(transport: Arc<dyn DecisionTransport>, cassette: Cassette) -> Result<OpenRouter, String> {
//!     Ok(OpenRouter::with_transport(OpenRouterConfig::default(), transport, "example-provider")?
//!         .with_cassette(cassette))
//! }
//!
//! # #[tokio::main(flavor = "current_thread")]
//! # async fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let directory = tempfile::tempdir()?;
//! let tape = directory.path().join("hedging.json");
//! let questions = BTreeMap::from([(
//!     "hedged".to_owned(),
//!     NoulQuestion::new("Does the sentence hedge its claim?"),
//! )]);
//! let sentence = serde_json::json!({ "sentence": "This might possibly work." });
//!
//! // Record: the miss goes to the provider and the answer is saved to the tape.
//! // The namespace is the model alias, so changing the model forces a re-record.
//! let namespace = OpenRouterConfig::default().model;
//! let recorder = client(Arc::new(Provider), Cassette::record(&tape, &namespace)?)?;
//! let DecisionOutcome::Evaluated(recorded) = recorder.decide(sentence.clone(), &questions).await?
//! else {
//!     return Err("a recording client does not plan".into());
//! };
//!
//! // Replay: the same request is answered from the tape.
//! let replayer = client(Arc::new(Offline), Cassette::replay(&tape)?)?;
//! let DecisionOutcome::Evaluated(replayed) = replayer.decide(sentence, &questions).await? else {
//!     return Err("a replaying client does not plan".into());
//! };
//! assert_eq!(replayed, recorded);
//!
//! // A request the tape does not hold fails loudly.
//! let other = serde_json::json!({ "sentence": "This works." });
//! let miss = replayer.decide(other, &questions).await.unwrap_err();
//! assert!(miss.contains("cassette miss"));
//! # Ok(())
//! # }
//! ```
use crate::decision_cache::decision_key;
use crate::decisions::Grounded;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Whether a cassette only replays, or also records live misses to its file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CassetteMode {
    /// Replay recorded answers only; a miss is an error, never a live call.
    Replay,
    /// Replay hits and record live misses, saving the file when it changes.
    Record,
}

#[derive(Default, Deserialize, Serialize)]
struct Tape {
    namespace: String,
    entries: BTreeMap<String, Grounded>,
}

/// A file-backed decision tape keyed on the full request, so a test replays a
/// paid, non-deterministic decision deterministically and offline. Clones share
/// one tape, matching how a client is cloned per artifact.
#[derive(Clone, Debug)]
pub struct Cassette {
    path: Arc<PathBuf>,
    namespace: Arc<String>,
    mode: CassetteMode,
    entries: Arc<Mutex<BTreeMap<String, Grounded>>>,
}

impl Cassette {
    /// Open a cassette for replay only. Keying matches the recording client's
    /// credential scope, endpoint, model namespace, and request body.
    ///
    /// # Errors
    /// Rejects an unreadable or malformed cassette file.
    pub fn replay(path: impl AsRef<Path>) -> Result<Self, String> {
        let tape = read(path.as_ref())?;
        Ok(Self::from_tape(
            path.as_ref().to_path_buf(),
            tape,
            CassetteMode::Replay,
        ))
    }

    /// Open a cassette for recording. Existing entries are kept and replayed;
    /// a live miss is fetched once and appended. An existing file must share the
    /// given `namespace` so a model-alias change forces a deliberate re-record.
    ///
    /// For a recording to replay against a host that also runs a persistent
    /// cache, pass the same `namespace` that cache was opened with (the model
    /// alias); the endpoint and credential scope must match too (ADR 0006, 0013).
    ///
    /// # Errors
    /// Rejects a blank namespace, a malformed file, or a namespace mismatch.
    pub fn record(path: impl AsRef<Path>, namespace: &str) -> Result<Self, String> {
        if namespace.trim().is_empty() {
            return Err("a recording cassette requires a namespace".into());
        }
        let tape = if path.as_ref().exists() {
            let tape = read(path.as_ref())?;
            if tape.namespace != namespace {
                return Err(format!(
                    "cassette namespace {:?} does not match {namespace:?}; re-record deliberately",
                    tape.namespace
                ));
            }
            tape
        } else {
            Tape {
                namespace: namespace.into(),
                entries: BTreeMap::new(),
            }
        };
        Ok(Self::from_tape(
            path.as_ref().to_path_buf(),
            tape,
            CassetteMode::Record,
        ))
    }

    fn from_tape(path: PathBuf, tape: Tape, mode: CassetteMode) -> Self {
        Self {
            path: Arc::new(path),
            namespace: Arc::new(tape.namespace),
            mode,
            entries: Arc::new(Mutex::new(tape.entries)),
        }
    }

    pub(crate) fn mode(&self) -> CassetteMode {
        self.mode
    }

    pub(crate) fn key(&self, endpoint: &str, scope: &str, body: &serde_json::Value) -> String {
        decision_key(&self.namespace, endpoint, scope, body)
    }

    pub(crate) fn lookup(&self, key: &str) -> Option<Grounded> {
        self.entries.lock().ok()?.get(key).cloned()
    }

    /// Append a recorded response and persist the tape in a stable, diffable order.
    ///
    /// The lock is held across serialize and write so concurrent record-mode
    /// misses (one client clone per artifact under `--jobs`) cannot drop each
    /// other's entries with a last-writer-wins full-file rewrite. The write goes
    /// to a sibling temp file and renames into place, so a crash mid-write leaves
    /// the previous tape intact.
    pub(crate) fn record_answers(&self, key: &str, grounded: &Grounded) -> Result<(), String> {
        let mut entries = self.entries.lock().map_err(|_| "cassette lock poisoned")?;
        entries.insert(key.to_owned(), grounded.clone());
        let snapshot = Tape {
            namespace: (*self.namespace).clone(),
            entries: entries.clone(),
        };
        let encoded =
            serde_json::to_string_pretty(&snapshot).map_err(|_| "cannot encode cassette")?;
        let temp = PathBuf::from(format!(
            "{}.tmp.{}",
            self.path.display(),
            std::process::id()
        ));
        std::fs::write(&temp, encoded).map_err(|e| format!("cannot write cassette: {e}"))?;
        std::fs::rename(&temp, self.path.as_ref())
            .map_err(|e| format!("cannot write cassette: {e}"))
    }
}

fn read(path: &Path) -> Result<Tape, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("cannot read cassette {}: {e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("invalid cassette {}: {e}", path.display()))
}
