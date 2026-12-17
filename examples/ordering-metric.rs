//! Metric ordering rule: on an earnings-call transcript, a "not financial advice"
//! disclaimer must fall within 30 seconds *before* each forward-looking claim it
//! gates (PSLRA/FTC). This builds a timed trace from cue timecodes with
//! [`timed_observations`] and runs the bounded [`Check::precedence`] pattern, so a
//! disclaimer that is technically earlier but minutes away still fails.
//!
//! Run with `cargo run --example ordering-metric`.
use omnicaliber_core::artifacts::audio::{Cue, Document, Transcription};
use omnicaliber_core::audio::timed_observations;
use omnicaliber_core::ordering::{Check, Metric, Proposition, Subject, Trace};
use std::ops::Range;

/// Classified spans an extractor would hand the trace builder: what each span is,
/// the subject it concerns (none here), and its byte range in reading order.
type Classified = Vec<(Proposition, Option<Subject>, Range<usize>)>;

/// A tiny sample transcript: (spoken text, start seconds, end seconds). The single
/// disclaimer early on gates the first claim (5 s later) but not the last claim
/// (two minutes later).
const CALL: &[(&str, f64, f64)] = &[
    ("Welcome to the call.", 0.0, 2.0),
    ("This is not financial advice.", 3.0, 6.0),
    ("We expect revenue to double next year.", 8.0, 12.0),
    ("Thanks for joining.", 60.0, 62.0),
    ("We expect margins to expand sharply.", 120.0, 125.0),
];

fn main() -> Result<(), String> {
    let disclaimer = Proposition::new("transcript.disclaimer");
    let claim = Proposition::new("transcript.forward-looking-claim");

    // The rule: each forward-looking claim must be gated by a disclaimer within 30 s.
    let rule = Check::precedence(disclaimer.clone(), claim.clone())
        .within_metric(Metric::Milliseconds(30_000));

    let (document, classified) = classify(CALL, &disclaimer, &claim)?;
    let trace = Trace::ordered(timed_observations(&document, classified)).complete(true);

    let report = rule.evaluate(&trace);
    if report.is_clean() {
        println!("clean: every claim is gated by a disclaimer within 30 s");
        return Ok(());
    }
    for violation in &report.violations {
        let (start, end) = violation
            .span
            .clone()
            .map_or((0, 0), |span| (span.start, span.end));
        println!(
            "within-30s: the claim at bytes {start}..{end} has no disclaimer in the preceding 30 s"
        );
    }
    if !report.inconclusive.is_empty() {
        return Err(format!(
            "Could not evaluate claims: {:?}",
            report.inconclusive
        ));
    }
    Ok(())
}

/// Build the sample transcript and classify each cue by a keyword heuristic, the
/// stand-in for a real extractor. Returns the spans already in reading order.
///
/// # Errors
/// Propagates transcript validation failures.
fn classify(
    cues: &[(&str, f64, f64)],
    disclaimer: &Proposition,
    claim: &Proposition,
) -> Result<(Document, Classified), String> {
    let document = Document::from_transcription(Transcription {
        complete: None,
        omissions: Vec::new(),
        duration: 130.0,
        provider: "sample".to_owned(),
        language: None,
        cues: cues
            .iter()
            .map(|&(text, start, end)| Cue {
                confidence: None,
                text: text.to_owned(),
                start,
                end,
                speaker: None,
            })
            .collect(),
    })?;

    // Cue texts are joined by single spaces, so each cue's byte span follows from
    // the running offset, matching how the transcript was assembled.
    let mut classified = Vec::new();
    let mut offset = 0;
    for &(text, _, _) in cues {
        let span = offset..offset + text.len();
        offset = span.end + 1;
        let lower = text.to_lowercase();
        let proposition = if lower.contains("not financial advice") {
            Some(disclaimer.clone())
        } else if lower.contains("we expect") {
            Some(claim.clone())
        } else {
            None
        };
        if let Some(proposition) = proposition {
            classified.push((proposition, None, span));
        }
    }
    Ok((document, classified))
}
