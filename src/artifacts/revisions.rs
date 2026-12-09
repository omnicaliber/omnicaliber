//! Revision and correspondence data shared by hosts and reports.
use super::evidence::{Location, Precision};
use serde::{Deserialize, Serialize};

/// Caller-owned document identity, independent of content and file names.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DocumentId {
    /// Namespace controlled by the calling application.
    pub namespace: String,
    /// Stable ID. Copies must receive new IDs; renames may retain this one.
    pub id: String,
}

/// All compatibility prerequisites for an evaluation scope.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Evaluation {
    /// Qualified rule and stable check identity.
    pub check: String,
    /// Caller-owned revision of rule semantics, including configuration.
    pub semantics: String,
    /// Extractor version, settings, and normalization contract.
    pub extraction: String,
    /// Dependency scope, such as body sentences or the whole document.
    pub scope: String,
    /// Complete evaluation of this scope, independently of document-wide coverage.
    pub complete: bool,
    /// Whether extraction coverage can establish absence in this dependency scope.
    pub absence_complete: bool,
}

/// One necessary evidence operand. Ordering and roles are significant.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Anchor {
    /// Named primary/supporting role.
    pub role: String,
    /// Story namespace; body and footer text cannot match each other.
    pub story: String,
    /// Exact required text; no fuzzy or whitespace normalization.
    pub text: String,
    /// Number of occurrences of this evidence in the evaluated snapshot scope.
    /// Count the input, not just reported findings. Unknown is zero.
    pub occurrences: usize,
}

/// Navigation for any adapter, separate from the evidence used for matching.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LocatedFragment {
    /// Primary or supporting semantic operand role.
    pub role: String,
    /// UTF-8 range in the adapter's representation, never assumed original bytes.
    pub span: std::ops::Range<usize>,
    /// Exact text in that representation.
    pub excerpt: String,
    /// Precision of the original location mapping.
    pub precision: Precision,
    /// Native source ranges, PDF rectangles, DOCX nodes, pixels, or audio cues.
    pub locations: Vec<Location>,
}

/// A snapshot occurrence with independent display context and matching evidence.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Occurrence {
    /// Unique within this snapshot, not a persistent identity.
    pub id: String,
    /// Evaluation compatibility and completeness.
    pub evaluation: Evaluation,
    /// Every required operand, including related passages.
    pub anchors: Vec<Anchor>,
    /// Snapshot-local UTF-8 operand ranges, never cross-revision identity.
    pub positions: Vec<std::ops::Range<usize>>,
    /// Current snapshot navigation, excluded from correspondence keys.
    pub locations: Vec<LocatedFragment>,
    /// Human-readable explanation, excluded from matching.
    pub message: String,
}

/// An immutable evaluated snapshot supplied by a caller.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Revision {
    /// Caller-owned logical identity.
    pub document: DocumentId,
    /// Original byte digest, not a logical identity.
    pub snapshot: String,
    /// Analysis representation digest.
    pub representation: String,
    /// Evaluated scopes, including successful scopes with no findings.
    pub evaluations: Vec<Evaluation>,
    /// Valid findings remain reportable alongside failures.
    pub occurrences: Vec<Occurrence>,
    /// Extraction or evaluation failures and omissions.
    pub failures: Vec<String>,
}

/// Public correspondence states. Only Exact can transfer acceptance.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// Unique unchanged evidence under compatible complete evaluation.
    Exact,
    /// Duplicate evidence or competing correspondences.
    Ambiguous,
    /// No compatible correspondence.
    Unmatched,
    /// Compatibility, completeness, or evidence cardinality is unknown.
    Unassessed,
}

/// An auditable decision for a current occurrence.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Match {
    /// Current snapshot-local occurrence ID.
    pub current: String,
    /// Prior occurrence candidates, retained for ambiguous decisions.
    pub candidates: Vec<String>,
    /// Correspondence strength.
    pub state: State,
    /// Evidence policy that produced this decision.
    pub reason: String,
    /// Accepted only for one exact predecessor explicitly accepted by the caller.
    pub accepted: bool,
}

/// Prior occurrence assessment. Missing evidence is not automatically resolved.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Previous {
    /// Prior occurrence ID.
    pub id: String,
    /// Whether a complete compatible evaluation establishes disappearance.
    pub resolved: bool,
    /// Why the record remains or is resolved.
    pub reason: String,
}

/// Lossless correspondence output, alongside the unchanged current revision.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Comparison {
    /// Algorithm/schema version, independent of extraction versions.
    pub version: u32,
    /// One decision per current occurrence.
    pub matches: Vec<Match>,
    /// One assessment per previous occurrence.
    pub previous: Vec<Previous>,
}
