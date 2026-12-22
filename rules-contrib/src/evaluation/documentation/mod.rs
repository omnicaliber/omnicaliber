//! Issue 9 documentation checks with explicit scope and caller-owned vocabulary.
mod counting;
mod markdown;
mod semantic;

use omnicaliber_core::{
    artifacts::markdown::{Document, ProseError},
    execution::Finding,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub(crate) use semantic::lint as lint_semantic;

/// Documentation policy. Dictionary permissions never imply approved usage.
#[derive(Clone, Debug, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DocumentationPolicy {
    /// Policy edition; only ASD-STE100 Issue 9 is implemented.
    pub edition: String,
    /// Declared reader need, independent of file placement.
    pub document_type: DocumentType,
    /// Default sentence mode. Override by exact section heading when necessary.
    pub mode: TextMode,
    /// Exact heading text to sentence mode.
    #[serde(default)]
    pub section_modes: BTreeMap<String, TextMode>,
    /// Role to exact heading text; an empty selector means the introduction.
    #[serde(default)]
    pub roles: BTreeMap<String, String>,
    /// Check declared content roles as well as prose.
    #[serde(default)]
    pub structure: bool,
    /// Exact multiword atoms under rule 8.6, with a reason for each.
    #[serde(default)]
    pub atoms: BTreeMap<String, String>,
    /// Narrow, exact quoted exceptions, with their reason and category.
    #[serde(default)]
    pub exceptions: Vec<Exception>,
    /// Optional caller-supplied general vocabulary. No ASD dictionary is bundled.
    pub dictionary: Option<Dictionary>,
    /// Technical vocabulary, separate from general approved vocabulary.
    #[serde(default)]
    pub technical_terms: Vec<VocabularyEntry>,
    /// Inclusive semantic violation threshold; scores are uncalibrated.
    #[serde(default = "threshold")]
    pub threshold: f64,
}
const fn threshold() -> f64 {
    0.85
}

/// Declared page purpose. This declaration is not evidence of actual purpose.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum DocumentType {
    /// Learning through a fixed exercise.
    Tutorial,
    /// Completing a task.
    HowTo,
    /// Looking up facts within a stated scope.
    Reference,
    /// Reasons and relationships.
    Explanation,
    /// Cross-type navigation.
    Navigation,
    /// Specifications and other technical prose outside Diátaxis site placement.
    Technical,
}
/// Sentence limits must follow the text's declared use, not its directory.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum TextMode {
    /// Maximum 20 words.
    Procedural,
    /// Maximum 25 words.
    Descriptive,
}
impl TextMode {
    const fn limit(self) -> usize {
        match self {
            Self::Procedural => 20,
            Self::Descriptive => 25,
        }
    }
}
/// A narrowly scoped exception. Only exact quoted text is exempted from lexical checks.
#[derive(Clone, Debug, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Exception {
    /// Exact decoded text, without quotation marks.
    pub text: String,
    /// Policy category: UI label, diagnostic, invalid example, or attributed evidence.
    pub category: ExceptionCategory,
    /// Attribution, expected violation, or reason that the literal must be retained.
    pub reason: String,
}
/// Permitted lexical exception categories.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum ExceptionCategory {
    /// Exact user interface label.
    UiLabel,
    /// Exact diagnostic.
    Diagnostic,
    /// Deliberately invalid example, identified by its expected finding.
    InvalidExample,
    /// Attributed quotation.
    AttributedEvidence,
}
/// Caller-owned vocabulary with edition and provenance.
#[derive(Clone, Debug, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Dictionary {
    /// Must match the policy edition.
    pub edition: String,
    /// License or permission under which the caller supplies the data.
    pub permission: String,
    /// Source and version of the supplied vocabulary.
    pub source: String,
    /// Explicit approved forms. Inflections are never inferred.
    pub entries: Vec<VocabularyEntry>,
}
/// One form, meaning, part of speech, and permitted context.
#[derive(Clone, Debug, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct VocabularyEntry {
    /// Literal approved spelling or multiword term.
    pub spelling: String,
    /// Approved part of speech.
    pub part_of_speech: String,
    /// Approved meaning.
    pub meaning: String,
    /// Permitted context or technical category.
    pub context: String,
}
impl DocumentationPolicy {
    /// Validate policy scope and supplied vocabulary, including disabled selections.
    ///
    /// # Errors
    /// Rejects other editions, empty evidence, and invalid thresholds.
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.edition != "ASD-STE100 Issue 9" {
            return Err("documentation requires ASD-STE100 Issue 9");
        }
        if !self.threshold.is_finite() || self.threshold <= 0.5 || self.threshold > 1.0 {
            return Err("documentation threshold must be in (0.5, 1]");
        }
        if self
            .atoms
            .iter()
            .any(|(term, reason)| term.trim().is_empty() || reason.trim().is_empty())
            || self
                .exceptions
                .iter()
                .any(|e| e.text.trim().is_empty() || e.reason.trim().is_empty())
        {
            return Err("documentation atoms and exceptions require exact text and a reason");
        }
        if let Some(dictionary) = &self.dictionary
            && (dictionary.edition != self.edition
                || dictionary.source.trim().is_empty()
                || dictionary.permission.trim().is_empty()
                || dictionary.entries.is_empty())
        {
            return Err(
                "documentation dictionary requires matching edition, provenance, permission, and entries",
            );
        }
        if self
            .technical_terms
            .iter()
            .chain(self.dictionary.iter().flat_map(|d| &d.entries))
            .any(|entry| {
                [
                    &entry.spelling,
                    &entry.part_of_speech,
                    &entry.meaning,
                    &entry.context,
                ]
                .iter()
                .any(|s| s.trim().is_empty())
            })
        {
            return Err(
                "documentation vocabulary requires spelling, meaning, part of speech, and context",
            );
        }
        Ok(())
    }
    pub(crate) fn check(&self, document: &Document<'_>) -> Result<Vec<Finding>, ProseError> {
        self.validate().map_err(|error| ProseError(error.into()))?;
        markdown::check(document, self)
    }
}
fn finding(check: &'static str, span: std::ops::Range<usize>, mut message: String) -> Finding {
    message.insert_str(0, "ASD-STE100 Issue 9 / documentation policy: ");
    Finding {
        rule_id: omnicaliber_core::rule_id::RuleId::from_static("omnicaliber/documentation"),
        finding_code: Some(check.into()),
        reference_type: None,
        message,
        span,
        related: Vec::new(),
        frequency: None,
        confidence: None,
        fix: None,
        structured: None,
    }
}
