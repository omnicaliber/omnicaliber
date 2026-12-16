//! Opt-in PDF policies over local, content-free observations.

use omnicaliber_core::{
    artifacts::pdf::{Capability, Document, ObservationKind},
    execution::Finding,
};

/// Checks available for PDF snapshots.
#[derive(Clone, Copy, Debug)]
pub enum PdfRule {
    /// Detect text retained beneath later opaque dark rectangles.
    CoveredText,
    /// Detect redaction annotations that have not been applied.
    UnappliedRedaction,
    /// Reject document embedded files and attachment annotations.
    NoEmbeddedFiles,
    /// Require a nonblank document Info title.
    TitleRequired,
}
impl PdfRule {
    /// All available PDF checks.
    pub const ALL: [Self; 4] = [
        Self::CoveredText,
        Self::UnappliedRedaction,
        Self::NoEmbeddedFiles,
        Self::TitleRequired,
    ];
    /// Analysis facts needed to evaluate this policy.
    #[must_use]
    pub const fn capability(self) -> Capability {
        match self {
            Self::TitleRequired => Capability::Metadata,
            Self::NoEmbeddedFiles => Capability::EmbeddedFiles,
            Self::UnappliedRedaction => Capability::RedactionAnnotations,
            Self::CoveredText => Capability::CoveredText,
        }
    }

    const fn kind(self) -> ObservationKind {
        match self {
            Self::CoveredText => ObservationKind::CoveredText,
            Self::UnappliedRedaction => ObservationKind::UnappliedRedaction,
            Self::NoEmbeddedFiles => ObservationKind::EmbeddedFiles,
            Self::TitleRequired => ObservationKind::MissingTitle,
        }
    }

    /// Stable configuration identifier.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::CoveredText => "omnicaliber/pdf-covered-text",
            Self::UnappliedRedaction => "omnicaliber/pdf-unapplied-redaction",
            Self::NoEmbeddedFiles => "omnicaliber/pdf-no-embedded-files",
            Self::TitleRequired => "omnicaliber/pdf-title-required",
        }
    }
}
impl PdfRule {
    /// Evaluate completed observations for this policy.
    #[must_use]
    pub fn check(self, document: &Document) -> omnicaliber_core::rules::CheckResult {
        if !matches!(document.analysis(self.capability()), Some(Ok(()))) {
            return omnicaliber_core::rules::CheckResult {
                errors: vec!["required PDF analysis is unavailable or incomplete".into()],
                ..omnicaliber_core::rules::CheckResult::default()
            };
        }
        let mut offset = 0;
        let mut findings = Vec::new();
        for item in document.observations() {
            let span = offset..offset + item.message.len();
            offset = span.end + 1;
            if item.kind == self.kind() {
                findings.push(Finding {
                    rule_id: omnicaliber_core::rule_id::RuleId::from_static(self.id()),
                    finding_code: None,
                    reference_type: None,
                    structured: None,
                    message: item.message.clone(),
                    span,
                    related: Vec::new(),
                    frequency: None,
                    confidence: None,
                    fix: None,
                });
            }
        }
        omnicaliber_core::rules::CheckResult {
            findings,
            ..omnicaliber_core::rules::CheckResult::default()
        }
    }
}
