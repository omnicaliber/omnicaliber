//! Render captured findings without performing checks or choosing gate policy.
//! Severity is supplied by the host, which resolves it from policy; the reporter
//! never defaults or decides it.
use crate::{
    artifacts::text::TextSource,
    execution::{Finding, run_results::OutcomeStatus},
    severity::Severity,
};

/// Most characters of an excerpt that readable text prints: eight lines of 80, as
/// in pytest.
const EXCERPT_CHARACTERS: usize = 640;
/// How many of those come from the end. A finding can run through blank lines to
/// the text that it reports, so the end can matter as much as the start.
const EXCERPT_END: usize = 128;

/// Whether printing this character could change the terminal or the order in which
/// other text appears.
fn unsafe_to_print(character: char) -> bool {
    character.is_control()
        || matches!(
            character,
            '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
        )
}

/// Text from a rule, a document, or a file name, on one line and without terminal
/// controls. Backslashes stay as they are: this is for reading, and JSON has the
/// original.
#[must_use]
pub fn escape_line(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        if unsafe_to_print(character) {
            escaped.extend(character.escape_default());
        } else {
            escaped.push(character);
        }
    }
    escaped
}

/// Text of several lines, such as a traceback, without terminal controls except
/// tabs. Later lines are indented, so none can pass as a diagnostic of its own.
#[must_use]
pub fn escape_lines(text: &str) -> String {
    let escape = |line: &str| line.split('\t').map(escape_line).collect::<Vec<_>>();
    text.lines()
        .map(|line| escape(line).join("\t"))
        .collect::<Vec<_>>()
        .join("\n  ")
}

/// JSON for a terminal. `serde_json` escapes only the ASCII controls.
fn terminal_json(value: &impl serde::Serialize) -> std::io::Result<String> {
    use std::fmt::Write;
    let json = serde_json::to_string(value).map_err(std::io::Error::other)?;
    let mut escaped = String::with_capacity(json.len());
    for character in json.chars() {
        if unsafe_to_print(character) {
            write!(escaped, "\\u{:04x}", u32::from(character)).map_err(std::io::Error::other)?;
        } else {
            escaped.push(character);
        }
    }
    Ok(escaped)
}

/// Quote an excerpt, leaving out the middle of a long one.
fn quote(text: &str) -> String {
    let count = text.chars().count();
    if count <= EXCERPT_CHARACTERS {
        return format!("{text:?}");
    }
    let at = |character| {
        text.char_indices()
            .nth(character)
            .map_or(text.len(), |(index, _)| index)
    };
    format!(
        "{:?} [characters left out: {}] {:?}",
        &text[..at(EXCERPT_CHARACTERS - EXCERPT_END)],
        count - EXCERPT_CHARACTERS,
        &text[at(count - EXCERPT_END)..]
    )
}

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
    let path = &escape_line(path);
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
        escape_line(&finding.message),
        confidence_suffix(finding),
    )?;
    if let Some(location) = &finding.structured {
        writeln!(output, "  structured: {}", terminal_json(location)?)?;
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
                    artifact.project,
                    escape_line(&artifact.path),
                    artifact.revision
                )?;
            }
            crate::execution::RelatedLocation::ExternalCitation {
                url,
                title,
                excerpts,
            } => {
                let title = title
                    .as_ref()
                    .map_or_else(String::new, |title| format!(" ({})", escape_line(title)));
                writeln!(output, "  cited source {}{title}", escape_line(url))?;
                for excerpt in excerpts {
                    writeln!(output, "    > {}", escape_line(excerpt))?;
                }
            }
            crate::execution::RelatedLocation::SameArtifact(_) => {}
            crate::execution::RelatedLocation::Structured { address, .. } => {
                writeln!(output, "  related structured: {}", terminal_json(address)?)?;
            }
        }
    }
    writeln!(output, "{}", terminal_json(&grounded.evidence())?)?;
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
    let path = &escape_line(path);
    let grounded = crate::execution::GroundedFinding::capture(document, finding.clone())
        .map_err(std::io::Error::other)?;
    write_grounded_finding(output, path, severity, &grounded)?;
    writeln!(
        output,
        "{path}: {severity}: {}: {}{}",
        finding.rule_id,
        escape_line(&finding.message),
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
    let path = &escape_line(path);
    writeln!(
        output,
        "  original snapshot: {}; precision: WholeArtifact",
        terminal_json(&finding.snapshot)?
    )?;
    let bounds = finding.bounds;
    writeln!(
        output,
        "{path}: {severity}: {}: Possible issue: {} (probability {:.2}); review whole image, pixels x={} y={} width={} height={}. No localized defect box is available.",
        finding.rule_id,
        escape_line(&finding.description),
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
    let path = &escape_line(path);
    writeln!(
        output,
        "{path}: {severity}: {}: {}{}",
        finding.finding().rule_id,
        escape_line(&finding.finding().message),
        confidence_suffix(finding.finding()),
    )?;
    if let Some(location) = &finding.finding().structured {
        writeln!(output, "  structured: {}", terminal_json(location)?)?;
    }
    writeln!(output, "{}", terminal_json(&finding.evidence())?)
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
                "{}: {}: {}: {}",
                escape_line(&failure.anchor(artifact.path())),
                failure.subject,
                match failure.status {
                    OutcomeStatus::Failed => "error",
                    OutcomeStatus::Inconclusive => "inconclusive",
                },
                escape_lines(&failure.to_string()),
            )?;
        }
        for unresolved in artifact.unresolved() {
            writeln!(
                output,
                "{}: {}",
                escape_line(artifact.path()),
                escape_lines(&unresolved.message)
            )?;
        }
    }
    for record in report.file_sets() {
        for failure in &record.failures {
            writeln!(output, "{}: error: {}", record.rule, escape_lines(failure))?;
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
            let speaker = speaker.as_deref().map_or_else(String::new, |speaker| {
                format!("; speaker {}", escape_line(speaker))
            });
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
            write!(output, "  {path}: node {}", escape_line(&node.pointer))?;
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

/// The fragment's own path, or the finding's `path`, which is already escaped.
fn fragment_path(fragment: &crate::execution::run_results::Fragment, path: &str) -> String {
    fragment
        .path
        .as_deref()
        .map_or_else(|| path.to_owned(), escape_line)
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
            fragment_path(fragment, path),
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

/// Quoted evidence, shortened when long, with a note when it is wider than the
/// problem. `None` when there is no text to show.
fn excerpt(fragment: &crate::execution::run_results::Fragment) -> Option<String> {
    use crate::artifacts::evidence::{Precision, RepresentationKind};
    if fragment.excerpt.is_empty() {
        return None;
    }
    let representation = fragment.evidence.representation();
    if representation.kind() != RepresentationKind::Source {
        return Some(quote(&fragment.excerpt));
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
    Some(format!("{}{note}", quote(&fragment.excerpt)))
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
            terminal_json(address)?
        )?;
    }
    if fragment.evidence.representation().kind() == RepresentationKind::Source {
        writeln!(
            output,
            "  {}:{}:{}: UTF-8 bytes [{}, {}): {:?}",
            fragment_path(fragment, path),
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
    let path = &escape_line(path);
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
            fragment_path(primary, path),
            primary.line,
            primary.column,
            finding.severity(),
            escape_line(&finding.message)
        )?;
    } else {
        writeln!(
            output,
            "{path}: {}: {id}: {}{confidence}",
            finding.severity(),
            escape_line(&finding.message)
        )?;
    }
    for (index, fragment) in finding.fragments().iter().enumerate() {
        match detail {
            Detail::Readable => write_excerpt(output, path, index, fragment)?,
            Detail::Evidence => write_spans(output, path, index, fragment)?,
        }
        // A worker can ground evidence in another source it declared.
        let path = &fragment_path(fragment, path);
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
                    writeln!(output, "  related file {}", escape_line(&artifact.path))?;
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
                    artifact.project,
                    escape_line(&artifact.path),
                    artifact.revision
                )?;
            }
            crate::execution::RelatedLocation::ExternalCitation {
                url,
                title,
                excerpts,
            } => {
                let title = title
                    .as_ref()
                    .map(|title| format!(" ({})", escape_line(title)))
                    .unwrap_or_default();
                writeln!(output, "  cited source {}{title}", escape_line(url))?;
                for excerpt in excerpts {
                    writeln!(output, "    > {}", escape_line(excerpt))?;
                }
            }
            _ => {}
        }
    }
    if detail == Detail::Evidence {
        writeln!(output, "{}", terminal_json(&finding.fragments())?)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every kind of character that text output escapes, between visible ones.
    const HOSTILE: &str = "a\u{1b}[31m\u{7}\u{9b}b\u{61c}\u{200f}\u{2028}\u{202e}\u{2066}c";

    fn safe(text: &str) -> bool {
        !text
            .chars()
            .any(|character| unsafe_to_print(character) && !matches!(character, '\n' | '\t'))
    }

    #[test]
    fn later_lines_are_indented_and_keep_their_tabs() {
        assert_eq!(
            escape_lines("Error\r\n\tat f\nx.md:1:1: error\u{1b}"),
            "Error\n  \tat f\n  x.md:1:1: error\\u{1b}"
        );
        assert!(safe(&escape_lines(HOSTILE)), "{}", escape_lines(HOSTILE));
    }

    #[test]
    fn terminal_json_is_safe_and_keeps_its_value() -> Result<(), Box<dyn std::error::Error>> {
        let json = terminal_json(&HOSTILE)?;
        assert!(safe(&json), "{json}");
        assert_eq!(serde_json::from_str::<String>(&json)?, HOSTILE);
        Ok(())
    }

    #[test]
    fn a_speaker_name_stays_on_its_line() -> std::io::Result<()> {
        let mut output = Vec::new();
        let location = crate::artifacts::evidence::Location::Audio {
            start: 0.0,
            end: 1.0,
            speaker: Some(format!("{HOSTILE}\nx.md:1:1: error")),
        };
        write_location(&mut output, "a.wav", &location)?;
        let output = String::from_utf8_lossy(&output);
        assert!(safe(&output), "{output}");
        assert_eq!(output.lines().count(), 1, "{output}");
        Ok(())
    }
}
