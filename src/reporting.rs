//! Render captured findings without performing checks or choosing gate policy.
//! Severity is supplied by the host, which resolves it from policy; the reporter
//! never defaults or decides it.
use crate::{
    artifacts::text::TextSource,
    execution::{Finding, run_results::OutcomeStatus},
    severity::Severity,
};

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

/// How much of a finding's evidence text output carries.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Detail {
    /// Original locations and excerpts.
    #[default]
    Readable,
    /// Also print byte spans and the serialized evidence under each finding.
    Evidence,
}

/// Render a library whole-run report using the existing text diagnostic layout.
///
/// # Errors
/// Propagates output failures. Policy and completion are supplied by the host.
pub fn write_run(
    output: &mut dyn std::io::Write,
    report: &crate::execution::run_results::RunReport,
    filter: FindingFilter,
    detail: Detail,
) -> std::io::Result<()> {
    for artifact in report.artifacts() {
        for finding in artifact
            .findings()
            .iter()
            .filter(|finding| !finding.accepted() && filter.includes(finding))
        {
            write_diagnostic(output, artifact.path(), finding, detail)?;
        }
        for failure in artifact.failures() {
            writeln!(
                output,
                "{}: {}: {}: {failure}",
                failure.anchor(artifact.path()),
                failure.subject,
                match failure.status {
                    OutcomeStatus::Failed => "error",
                    OutcomeStatus::Inconclusive => "inconclusive",
                },
            )?;
        }
        for unresolved in artifact.unresolved() {
            writeln!(output, "{}: {}", artifact.path(), unresolved.message)?;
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
            && finding.severity() >= self.minimum
            && (self.show_accepted || !finding.accepted())
            && (self.show_low_confidence || !finding.low_confidence())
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

/// Print where derived text came from in the original file. Source positions and
/// whole-file evidence are already on the finding's own lines.
fn write_location(
    output: &mut dyn std::io::Write,
    path: &str,
    location: &crate::artifacts::evidence::Location,
) -> std::io::Result<()> {
    use crate::artifacts::evidence::Location;
    match location {
        Location::Pixels { bounds, confidence } => {
            let confidence =
                confidence.map_or_else(|| "unavailable".into(), |value| format!("{value:.2}"));
            writeln!(
                output,
                "  {path}: pixels x={} y={} width={} height={}; OCR confidence={confidence}",
                bounds.x, bounds.y, bounds.width, bounds.height
            )?;
        }
        Location::Audio {
            start,
            end,
            speaker,
        } => {
            let speaker = speaker
                .as_deref()
                .map_or_else(String::new, |speaker| format!("; speaker {speaker}"));
            writeln!(output, "  {path}: audio {start:.2}-{end:.2}s{speaker}")?;
        }
        Location::Pdf {
            page: Some(page),
            bounds,
        } => {
            write!(output, "  {path}: page {page}")?;
            if let Some(bounds) = bounds {
                write!(output, ", PDF coordinates {}", rectangle(*bounds))?;
            }
            writeln!(output)?;
        }
        Location::DerivedNode { node, .. } => {
            write!(output, "  {path}: node {}", node.pointer)?;
            if let Some([row, column]) = node.cell {
                write!(output, ", table row {} column {}", row + 1, column + 1)?;
            }
            if let Some(page) = node.approximate_page {
                write!(output, ", about page {page}")?;
            }
            if !node.headings.is_empty() {
                write!(output, " under {:?}", node.headings.join(" > "))?;
            }
            writeln!(output)?;
        }
        // `write_page_regions` covers PDF words.
        Location::PdfText { .. }
        | Location::Text(_)
        | Location::WholeArtifact
        | Location::Pdf { page: None, .. } => {}
    }
    Ok(())
}

/// Print one enclosing rectangle per page, since PDF text records every word.
fn write_page_regions(
    output: &mut dyn std::io::Write,
    path: &str,
    locations: &[crate::artifacts::evidence::Location],
) -> std::io::Result<()> {
    let mut pages = std::collections::BTreeMap::<usize, [f64; 4]>::new();
    for location in locations {
        if let crate::artifacts::evidence::Location::PdfText { page, bounds, .. } = location {
            pages
                .entry(*page)
                .and_modify(|region| {
                    *region = [
                        region[0].min(bounds[0]),
                        region[1].min(bounds[1]),
                        region[2].max(bounds[2]),
                        region[3].max(bounds[3]),
                    ];
                })
                .or_insert(*bounds);
        }
    }
    for (page, region) in pages {
        writeln!(
            output,
            "  {path}: page {page}, within {} points from the top left",
            rectangle(region)
        )?;
    }
    Ok(())
}

/// A rectangle's four page coordinates, rounded for reading.
fn rectangle(bounds: [f64; 4]) -> String {
    let [x0, y0, x1, y1] = bounds;
    format!("[{x0:.0}, {y0:.0}, {x1:.0}, {y1:.0}]")
}

/// Print a fragment's record address and excerpt for a reader. The finding's first
/// line already gives the primary position, so only related fragments repeat theirs.
fn write_excerpt(
    output: &mut dyn std::io::Write,
    path: &str,
    index: usize,
    fragment: &crate::execution::run_results::Fragment,
) -> std::io::Result<()> {
    use crate::artifacts::evidence::RepresentationKind;
    let kind = fragment.evidence.representation().kind();
    let address = fragment.structured.as_ref().and_then(address);
    let excerpt = match kind {
        // Generated observations: the message already says what was observed.
        RepresentationKind::PdfInventory | RepresentationKind::ImagePixels => None,
        _ => excerpt(fragment),
    };
    if index > 0 && kind == RepresentationKind::Source {
        write!(
            output,
            "  {}:{}:{}",
            fragment.path.as_deref().unwrap_or(path),
            fragment.line,
            fragment.column
        )?;
        for part in [address, excerpt].into_iter().flatten() {
            write!(output, ": {part}")?;
        }
        return writeln!(output);
    }
    for part in [address, excerpt].into_iter().flatten() {
        writeln!(output, "  {part}")?;
    }
    Ok(())
}

/// The record and field that a structured address names, if it names either.
fn address(address: &crate::artifacts::structured::RecordLocation) -> Option<String> {
    let record = address
        .record_id
        .as_ref()
        .map(|id| format!("record {id:?}"));
    let pointer = format!("{}{}", address.record_pointer, address.field_pointer);
    let field = (!pointer.is_empty()).then(|| format!("field {pointer:?}"));
    match (record, field) {
        (Some(record), Some(field)) => Some(format!("{record}, {field}")),
        (record, field) => record.or(field),
    }
}

/// Quoted evidence, saying when it is wider than the problem. `None` when there
/// is no text to show.
fn excerpt(fragment: &crate::execution::run_results::Fragment) -> Option<String> {
    use crate::artifacts::evidence::{Precision, RepresentationKind};
    if fragment.excerpt.is_empty() {
        return None;
    }
    let representation = fragment.evidence.representation();
    if representation.kind() != RepresentationKind::Source {
        return Some(format!("{:?}", fragment.excerpt));
    }
    // Repeating a file of many lines would bury the finding. A root JSON value
    // ends before the file's final line break.
    let rest = representation
        .original()
        .byte_length()
        .saturating_sub(fragment.span.len());
    if fragment.span.start == 0 && rest <= 2 && fragment.excerpt.trim_end().contains('\n') {
        return Some("(whole file)".into());
    }
    let coarse = fragment.evidence.precision() == Precision::Coarse
        || fragment
            .structured
            .as_ref()
            .is_some_and(|address| address.coarse);
    let note = if coarse {
        " (approximate location)"
    } else {
        ""
    };
    Some(format!("{:?}{note}", fragment.excerpt))
}

/// Print a fragment's record address and exact byte span.
fn write_spans(
    output: &mut dyn std::io::Write,
    path: &str,
    index: usize,
    fragment: &crate::execution::run_results::Fragment,
) -> std::io::Result<()> {
    use crate::artifacts::evidence::RepresentationKind;
    if let Some(address) = &fragment.structured {
        writeln!(
            output,
            "  {}structured: {}",
            if index == 0 { "" } else { "related " },
            serde_json::to_string(address).map_err(std::io::Error::other)?
        )?;
    }
    if fragment.evidence.representation().kind() == RepresentationKind::Source {
        writeln!(
            output,
            "  {}:{}:{}: UTF-8 bytes [{}, {}): {:?}",
            fragment.path.as_deref().unwrap_or(path),
            fragment.line,
            fragment.column,
            fragment.span.start,
            fragment.span.end,
            fragment.excerpt
        )
    } else {
        writeln!(
            output,
            "  derived UTF-8 bytes [{}, {}): {:?}",
            fragment.span.start, fragment.span.end, fragment.excerpt
        )
    }
}

/// Render an already captured diagnostic without accessing or reevaluating its input.
/// # Errors
/// Rejects absent evidence and propagates output failures.
pub fn write_diagnostic(
    output: &mut dyn std::io::Write,
    path: &str,
    finding: &crate::execution::run_results::Diagnostic,
    detail: Detail,
) -> std::io::Result<()> {
    use crate::artifacts::evidence::RepresentationKind;
    let primary = finding.primary();
    let id = finding.rule_id.as_str();
    let confidence = finding
        .confidence
        .map(|value| format!(" (confidence {value:.2})"))
        .unwrap_or_default();
    if primary.evidence.representation().kind() == RepresentationKind::Source {
        writeln!(
            output,
            "{}:{}:{}: {}: {id}: {}{confidence}",
            primary.path.as_deref().unwrap_or(path),
            primary.line,
            primary.column,
            finding.severity(),
            finding.message
        )?;
    } else {
        writeln!(
            output,
            "{path}: {}: {id}: {}{confidence}",
            finding.severity(),
            finding.message
        )?;
    }
    for (index, fragment) in finding.fragments().iter().enumerate() {
        match detail {
            Detail::Readable => write_excerpt(output, path, index, fragment)?,
            Detail::Evidence => write_spans(output, path, index, fragment)?,
        }
        // A worker can ground evidence in another source it declared.
        let path = fragment.path.as_deref().unwrap_or(path);
        for location in fragment.evidence.locations() {
            write_location(output, path, location)?;
        }
        write_page_regions(output, path, fragment.evidence.locations())?;
    }
    let mut related = std::collections::BTreeSet::new();
    for location in &finding.related {
        match location {
            crate::execution::RelatedLocation::CrossArtifact { artifact, .. }
                if detail == Detail::Readable =>
            {
                // An extracted image's parent is the checked file itself.
                if artifact.path != "<input>" && related.insert(artifact) {
                    writeln!(output, "  related file {}", artifact.path)?;
                }
            }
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
    if detail == Detail::Evidence {
        serde_json::to_writer(&mut *output, finding.fragments()).map_err(std::io::Error::other)?;
        writeln!(output)?;
    }
    Ok(())
}
