//! Render captured findings without performing checks or choosing gate policy.
//! Severity is supplied by the host, which resolves it from policy; the reporter
//! never defaults or decides it.
use crate::{artifacts::text::TextSource, execution::Finding, severity::Severity};

/// The finding's same-snapshot related spans, which address the inspected
/// document. Cross-artifact related locations are rendered separately, by
/// identity, since they have no span here.
fn same_artifact_spans(finding: &Finding) -> Vec<std::ops::Range<usize>> {
    finding
        .related
        .iter()
        .filter_map(|location| match location {
            crate::execution::RelatedLocation::SameArtifact(span)
            | crate::execution::RelatedLocation::Structured { span, .. } => Some(span.clone()),
            crate::execution::RelatedLocation::CrossArtifact { .. }
            | crate::execution::RelatedLocation::ExternalCitation { .. } => None,
        })
        .collect()
}

/// ` (confidence 0.87)` when a finding carries a model probability, else empty.
fn confidence_suffix(finding: &Finding) -> String {
    finding
        .confidence
        .map(|value| format!(" (confidence {value:.2})"))
        .unwrap_or_default()
}

/// Write a text diagnostic and its original source evidence.
///
/// # Errors
/// Returns invalid-location errors and propagates writer failures.
pub fn write_finding(
    output: &mut dyn std::io::Write,
    path: &str,
    document: &(impl TextSource + ?Sized),
    severity: Severity,
    finding: &Finding,
) -> std::io::Result<()> {
    let grounded = crate::execution::GroundedFinding::capture(document, finding.clone())
        .map_err(std::io::Error::other)?;
    if !matches!(
        grounded.evidence().primary().representation().kind(),
        crate::artifacts::evidence::RepresentationKind::Source
    ) {
        return write_grounded_finding(output, path, severity, &grounded);
    }
    let position = document
        .position(finding.span.start)
        .ok_or_else(|| std::io::Error::other("invalid finding span"))?;
    writeln!(
        output,
        "{path}:{}:{}: {severity}: {}: {}{}",
        position.line,
        position.column,
        finding.rule_id,
        finding.message,
        confidence_suffix(finding),
    )?;
    if let Some(location) = &finding.structured {
        writeln!(
            output,
            "  structured: {}",
            serde_json::to_string(location).map_err(std::io::Error::other)?
        )?;
    }
    let mut spans = finding.frequency.as_ref().map_or_else(
        || vec![finding.span.clone()],
        |result| {
            result
                .occurrences
                .iter()
                .flat_map(|item| item.spans.clone())
                .collect()
        },
    );
    spans.extend(same_artifact_spans(finding));
    for span in spans {
        let position = document
            .position(span.start)
            .ok_or_else(|| std::io::Error::other("invalid evidence span"))?;
        writeln!(
            output,
            "  {path}:{}:{}: UTF-8 bytes [{}, {}): {:?}",
            position.line,
            position.column,
            span.start,
            span.end,
            document
                .source_text(span.clone())
                .ok_or_else(|| std::io::Error::other("invalid evidence span"))?
        )?;
    }
    for location in &finding.related {
        match location {
            crate::execution::RelatedLocation::CrossArtifact { artifact, anchor } => {
                let anchor = anchor.as_ref().map_or_else(String::new, |span| {
                    format!(" UTF-8 bytes [{}, {})", span.start, span.end)
                });
                writeln!(
                    output,
                    "  related artifact {}:{}@{}{anchor}",
                    artifact.project, artifact.path, artifact.revision
                )?;
            }
            crate::execution::RelatedLocation::ExternalCitation {
                url,
                title,
                excerpts,
            } => {
                let title = title
                    .as_ref()
                    .map_or_else(String::new, |title| format!(" ({title})"));
                writeln!(output, "  cited source {url}{title}")?;
                for excerpt in excerpts {
                    writeln!(output, "    > {excerpt}")?;
                }
            }
            crate::execution::RelatedLocation::SameArtifact(_) => {}
            crate::execution::RelatedLocation::Structured { address, .. } => {
                writeln!(
                    output,
                    "  related structured: {}",
                    serde_json::to_string(address).map_err(std::io::Error::other)?
                )?;
            }
        }
    }
    serde_json::to_writer(&mut *output, grounded.evidence()).map_err(std::io::Error::other)?;
    writeln!(output)?;
    Ok(())
}

/// Write an OCR finding with transcript evidence and word rectangles in pixels.
///
/// # Errors
/// Propagates output failures.
pub fn write_image_finding(
    output: &mut dyn std::io::Write,
    path: &str,
    document: &crate::artifacts::image::Document,
    severity: Severity,
    finding: &Finding,
) -> std::io::Result<()> {
    let grounded = crate::execution::GroundedFinding::capture(document, finding.clone())
        .map_err(std::io::Error::other)?;
    write_grounded_finding(output, path, severity, &grounded)?;
    writeln!(
        output,
        "{path}: {severity}: {}: {}{}",
        finding.rule_id,
        finding.message,
        confidence_suffix(finding),
    )?;
    let mut spans = finding.frequency.as_ref().map_or_else(
        || vec![finding.span.clone()],
        |result| {
            result
                .occurrences
                .iter()
                .flat_map(|item| item.spans.clone())
                .collect()
        },
    );
    let mut seen = std::collections::HashSet::new();
    spans.extend(same_artifact_spans(finding));
    for span in spans {
        for word in document.evidence(span) {
            if !seen.insert(word.span.start) {
                continue;
            }
            let bounds = word.bounds;
            let confidence = word
                .confidence
                .map_or_else(|| "unavailable".into(), |score| format!("{score:.2}"));
            writeln!(
                output,
                "  {path}: pixels x={} y={} width={} height={}; OCR confidence={}; transcript UTF-8 bytes [{}, {}): {:?}",
                bounds.x,
                bounds.y,
                bounds.width,
                bounds.height,
                confidence,
                word.span.start,
                word.span.end,
                document.source_text(word.span.clone()).unwrap_or_default()
            )?;
        }
    }
    Ok(())
}

/// Write a visual finding with whole-image evidence rather than text offsets.
///
/// # Errors
/// Propagates output failures.
pub fn write_visual_finding(
    output: &mut dyn std::io::Write,
    path: &str,
    severity: Severity,
    finding: &crate::visual::VisualFinding,
) -> std::io::Result<()> {
    writeln!(
        output,
        "  original snapshot: {}; precision: WholeArtifact",
        serde_json::to_string(&finding.snapshot).map_err(std::io::Error::other)?
    )?;
    let bounds = finding.bounds;
    writeln!(
        output,
        "{path}: {severity}: {}: Possible issue: {} (probability {:.2}); review whole image, pixels x={} y={} width={} height={}. No localized defect box is available.",
        finding.rule_id,
        finding.description,
        finding.probability,
        bounds.x,
        bounds.y,
        bounds.width,
        bounds.height,
    )
}

/// Render captured evidence without reading an artifact or recovering locations.
///
/// # Errors
/// Propagates serialization and output failures.
pub fn write_grounded_finding(
    output: &mut dyn std::io::Write,
    path: &str,
    severity: Severity,
    finding: &crate::execution::GroundedFinding,
) -> std::io::Result<()> {
    writeln!(
        output,
        "{path}: {severity}: {}: {}{}",
        finding.finding().rule_id,
        finding.finding().message,
        confidence_suffix(finding.finding()),
    )?;
    if let Some(location) = &finding.finding().structured {
        writeln!(
            output,
            "  structured: {}",
            serde_json::to_string(location).map_err(std::io::Error::other)?
        )?;
    }
    serde_json::to_writer(&mut *output, finding.evidence()).map_err(std::io::Error::other)?;
    writeln!(output)
}

/// Render a library whole-run report using the existing text diagnostic layout.
///
/// # Errors
/// Propagates output failures. Policy and completion are supplied by the host.
pub fn write_run(
    output: &mut dyn std::io::Write,
    report: &crate::execution::run_results::RunReport,
    filter: FindingFilter,
) -> std::io::Result<()> {
    for artifact in report.artifacts() {
        for finding in artifact
            .findings()
            .iter()
            .filter(|finding| !finding.accepted && filter.includes(finding))
        {
            if let Some(primary) = finding.fragments.first() {
                if primary.evidence.representation().kind()
                    == crate::artifacts::evidence::RepresentationKind::Source
                {
                    writeln!(
                        output,
                        "{}:{}:{}: {}: {}",
                        primary.path.as_deref().unwrap_or(artifact.path()),
                        primary.line,
                        primary.column,
                        finding.rule_id,
                        finding.message
                    )?;
                } else {
                    writeln!(
                        output,
                        "{}: {}: {}",
                        artifact.path(),
                        finding.rule_id,
                        finding.message
                    )?;
                }
            }
            for fragment in &finding.fragments {
                if fragment.evidence.representation().kind()
                    == crate::artifacts::evidence::RepresentationKind::Source
                {
                    writeln!(
                        output,
                        "  {}:{}:{}: UTF-8 bytes [{}, {}): {:?}",
                        fragment.path.as_deref().unwrap_or(artifact.path()),
                        fragment.line,
                        fragment.column,
                        fragment.span.start,
                        fragment.span.end,
                        fragment.excerpt
                    )?;
                } else {
                    writeln!(
                        output,
                        "  derived UTF-8 bytes [{}, {}): {:?}",
                        fragment.span.start, fragment.span.end, fragment.excerpt
                    )?;
                }
                serde_json::to_writer(&mut *output, &fragment.evidence)
                    .map_err(std::io::Error::other)?;
                writeln!(output)?;
                if let Some(address) = &fragment.structured {
                    write!(output, "  structured: ")?;
                    serde_json::to_writer(&mut *output, address).map_err(std::io::Error::other)?;
                    writeln!(output)?;
                }
            }
        }
        for failure in artifact.failures() {
            writeln!(
                output,
                "{}: {}: error: {}",
                artifact.path(),
                failure.extension,
                failure.message
            )?;
        }
    }
    writeln!(
        output,
        "completion: {:?}; gate: {:?}",
        report.completion(),
        report.gate()
    )
}

/// Display selection applied without changing captured results or gate policy.
#[derive(Clone, Copy)]
pub struct FindingFilter {
    /// Lowest severity included in output.
    pub minimum: Severity,
    /// Hide all findings while retaining failures and completion.
    pub quiet: bool,
    /// Include accepted findings in the display projection.
    pub show_accepted: bool,
    /// Include findings below their configured confidence threshold.
    pub show_low_confidence: bool,
}
impl Default for FindingFilter {
    fn default() -> Self {
        Self {
            minimum: Severity::Info,
            quiet: false,
            show_accepted: true,
            show_low_confidence: true,
        }
    }
}
impl FindingFilter {
    /// Whether a finding is visible under the display selection.
    #[must_use]
    pub fn includes(self, finding: &crate::execution::run_results::Diagnostic) -> bool {
        !self.quiet
            && finding.severity >= self.minimum
            && (self.show_accepted || !finding.accepted)
            && (self.show_low_confidence || !finding.low_confidence)
    }
    /// Serialize a display projection while preserving the captured gate.
    /// # Errors
    /// Propagates serialization errors.
    pub fn project(
        self,
        report: &crate::execution::run_results::RunReport,
    ) -> Result<serde_json::Value, serde_json::Error> {
        let mut value = serde_json::to_value(report)?;
        for (index, artifact) in report.artifacts().iter().enumerate() {
            value["artifacts"][index]["findings"] = serde_json::to_value(
                artifact
                    .findings()
                    .iter()
                    .filter(|finding| self.includes(finding))
                    .collect::<Vec<_>>(),
            )?;
        }
        Ok(value)
    }
}

/// Render an already captured diagnostic without accessing or reevaluating its input.
/// # Errors
/// Rejects absent evidence and propagates output failures.
pub fn write_diagnostic(
    output: &mut dyn std::io::Write,
    path: &str,
    finding: &crate::execution::run_results::Diagnostic,
) -> std::io::Result<()> {
    use crate::artifacts::evidence::RepresentationKind;
    let primary = finding
        .fragments
        .first()
        .ok_or_else(|| std::io::Error::other("missing diagnostic evidence"))?;
    let id = finding.rule_id.as_str();
    let confidence = finding
        .confidence
        .map(|value| format!(" (confidence {value:.2})"))
        .unwrap_or_default();
    if primary.evidence.representation().kind() == RepresentationKind::Source {
        writeln!(
            output,
            "{path}:{}:{}: {}: {id}: {}{confidence}",
            primary.line, primary.column, finding.severity, finding.message
        )?;
    } else {
        writeln!(
            output,
            "{path}: {}: {id}: {}{confidence}",
            finding.severity, finding.message
        )?;
    }
    for (index, fragment) in finding.fragments.iter().enumerate() {
        if let Some(address) = &fragment.structured {
            write!(
                output,
                "  {}structured: ",
                if index == 0 { "" } else { "related " }
            )?;
            serde_json::to_writer(&mut *output, address).map_err(std::io::Error::other)?;
            writeln!(output)?;
        }
        if fragment.evidence.representation().kind() == RepresentationKind::Source {
            writeln!(
                output,
                "  {path}:{}:{}: UTF-8 bytes [{}, {}): {:?}",
                fragment.line,
                fragment.column,
                fragment.span.start,
                fragment.span.end,
                fragment.excerpt
            )?;
        } else {
            writeln!(
                output,
                "  derived UTF-8 bytes [{}, {}): {:?}",
                fragment.span.start, fragment.span.end, fragment.excerpt
            )?;
        }
        for location in fragment.evidence.locations() {
            if let crate::artifacts::evidence::Location::Pixels { bounds, confidence } = location {
                let confidence =
                    confidence.map_or_else(|| "unavailable".into(), |value| format!("{value:.2}"));
                writeln!(
                    output,
                    "  {path}: pixels x={} y={} width={} height={}; OCR confidence={confidence}",
                    bounds.x, bounds.y, bounds.width, bounds.height
                )?;
            }
        }
    }
    for location in &finding.related {
        match location {
            crate::execution::RelatedLocation::CrossArtifact { artifact, anchor } => {
                let anchor = anchor
                    .as_ref()
                    .map(|span| format!(" UTF-8 bytes [{}, {})", span.start, span.end))
                    .unwrap_or_default();
                writeln!(
                    output,
                    "  related artifact {}:{}@{}{anchor}",
                    artifact.project, artifact.path, artifact.revision
                )?;
            }
            crate::execution::RelatedLocation::ExternalCitation {
                url,
                title,
                excerpts,
            } => {
                let title = title
                    .as_ref()
                    .map(|title| format!(" ({title})"))
                    .unwrap_or_default();
                writeln!(output, "  cited source {url}{title}")?;
                for excerpt in excerpts {
                    writeln!(output, "    > {excerpt}")?;
                }
            }
            _ => {}
        }
    }
    serde_json::to_writer(&mut *output, &finding.fragments).map_err(std::io::Error::other)?;
    writeln!(output)
}
