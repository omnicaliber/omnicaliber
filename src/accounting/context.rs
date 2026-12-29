//! Diagnostic identity shared by accounting and execution, without provider dependencies.
use serde::Serialize;

/// Attribution for one logical decision, shared by all of its HTTP attempts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RequestContext {
    /// Process-local identity, unique across clients and accounts.
    pub request_id: u64,
    /// Extracted prose byte range and document word count for trial attribution.
    #[serde(skip)]
    pub prose_target: Option<(std::ops::Range<usize>, usize)>,
    /// Batch question IDs and their extracted prose ranges.
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub prose_targets: std::collections::BTreeMap<String, std::ops::Range<usize>>,
    /// Host-supplied artifact label or an opaque identity for an unnamed input.
    pub artifact: String,
    /// Rule that submitted the decision.
    pub rule_id: String,
    /// Named source snapshots captured by the host for this check.
    pub sources: std::collections::BTreeMap<String, SourceSnapshot>,
}
impl RequestContext {
    /// Allocate a fresh logical request. Labels must not contain content or secrets.
    #[must_use]
    pub fn new(artifact: impl Into<String>, rule_id: impl Into<String>) -> Self {
        Self {
            request_id: next_identity(),
            prose_target: None,
            prose_targets: std::collections::BTreeMap::new(),
            artifact: artifact.into(),
            rule_id: rule_id.into(),
            sources: std::collections::BTreeMap::new(),
        }
    }
}
pub(crate) fn next_identity() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// Original source attribution, independent of the model request's cache key.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SourceSnapshot {
    /// Source role in the policy.
    pub role: String,
    /// Host-resolved artifact path.
    pub path: String,
    /// SHA-256 of the captured source bytes.
    pub digest: String,
    /// Captured byte count.
    pub byte_length: u64,
}
