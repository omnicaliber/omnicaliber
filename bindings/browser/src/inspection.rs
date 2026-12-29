//! Transient browser presentation of the current run's claim analysis.
use omnicaliber_core::{
    artifacts::markdown::{Document, NodeKind},
    artifacts::text::TextSource,
    claims::{ClaimAnalysis, Feature, FeatureStatus, VerificationStatus},
};
use serde::Serialize;
use serde_json::{Value, json};

pub(super) fn inspect(document: &Document<'_>, analyses: &[ClaimAnalysis]) -> Value {
    let mut captures = claim_captures(document.source(), analyses);
    let offsets = utf16_offsets(document.source());
    captures.push(structure(document, &offsets));
    json!({"captures": captures})
}

fn utf16_offsets(source: &str) -> Vec<usize> {
    let mut offsets = vec![0; source.len() + 1];
    let mut utf16_offset = 0;
    for (byte, character) in source.char_indices() {
        offsets[byte] = utf16_offset;
        utf16_offset += character.len_utf16();
    }
    offsets[source.len()] = utf16_offset;
    offsets
}

pub(super) fn inspect_claims(source: &str, analyses: &[ClaimAnalysis]) -> Value {
    json!({"captures": claim_captures(source, analyses)})
}

fn claim_captures(source: &str, analyses: &[ClaimAnalysis]) -> Vec<Value> {
    let offsets = utf16_offsets(source);
    analyses.iter().enumerate().map(|(index, analysis)| {
        let matches = analysis.matches_source(source);
        let concepts: Vec<_> = analysis.overlay.claims().zip(&analysis.evaluations).map(|(claim, evaluation)| {
            let spans: Vec<_> = std::iter::once(&claim.span).chain(&claim.supporting_spans).collect();
            let utf16: Vec<_> = spans.iter().zip(&evaluation.evidence).filter_map(|(span, evidence)| {
                if !matches || evidence.is_err() { return None; }
                if !source.is_char_boundary(span.start) || !source.is_char_boundary(span.end) { return None; }
                Some(json!({"start": offsets[span.start], "end": offsets[span.end]}))
            }).collect();
            let (features, error) = match &evaluation.features {
                FeatureStatus::NotRequested => ("not_requested", None),
                FeatureStatus::Completed => ("completed", None),
                FeatureStatus::Planned => ("planned", None),
                FeatureStatus::Failed(error) => ("failed", Some(error)),
            };
            let verification = match evaluation.verification {
                VerificationStatus::NotRequested => "not_requested",
                VerificationStatus::Withheld => "withheld",
                VerificationStatus::Skipped => "skipped",
                VerificationStatus::Planned => "planned",
                VerificationStatus::Failed => "failed",
                VerificationStatus::Verdict(verdict) => verdict.finding_code(),
                VerificationStatus::PriorContradicted => "prior_contradicted",
            };
            json!({
                "id": format!("{index}:{}", claim.id.0), "kind": claim.kind.as_str(), "label": claim.text,
                "origin": "Claim extraction",
                "status": features, "verification": verification, "error": error,
                "properties": {"verifiable": claim.verifiable, "open_world_suitable": feature(claim.open_world_suitable.as_ref()), "salience": feature(claim.salience.as_ref()), "prior_contradicted": feature(claim.prior_contradicted.as_ref())},
                "spans": spans, "utf16": utf16, "evidence": evaluation.evidence,
            })
        }).collect();
        json!({"extraction": format!("{:?}", analysis.overlay.state()).to_lowercase(),
            "scope": "Sentence candidates in eligible prose, excluding suppressed candidates",
            "suppressed_candidates": analysis.suppressed_candidates, "errors": analysis.errors,
            "concepts": concepts})
    }).collect()
}

fn feature<T: Serialize>(feature: Option<&Feature<T>>) -> Value {
    feature.map_or(Value::Null, |feature| {
        json!({
            "value": feature.value, "producer": feature.producer,
            "model": feature.model, "uncertainty": feature.uncertainty,
        })
    })
}

fn structure(document: &Document<'_>, offsets: &[usize]) -> Value {
    let concepts: Vec<_> = document.nodes().iter().enumerate().filter_map(|(index, node)| {
        let (kind, properties) = match node.kind() {
            NodeKind::Document | NodeKind::Text(_) | NodeKind::SoftBreak | NodeKind::HardBreak => return None,
            NodeKind::Heading(level) => ("Heading", json!({"level": level})),
            NodeKind::Link(link) => ("Link", json!({"destination": link.destination, "title": link.title, "reference_label": link.label, "syntax": format!("{:?}", link.kind)})),
            NodeKind::Image(link) => ("Image", json!({"destination": link.destination, "title": link.title, "reference_label": link.label})),
            NodeKind::Paragraph => ("Paragraph", json!({})),
            NodeKind::BlockQuote => ("BlockQuote", json!({})),
            NodeKind::List(start) => ("List", json!({"ordered": start.is_some(), "start": start})),
            NodeKind::Item => ("ListItem", json!({})),
            NodeKind::CodeBlock(info) => ("CodeBlock", json!({"info": info})),
            NodeKind::Code(text) => ("InlineCode", json!({"text": text})),
            NodeKind::Emphasis => ("Emphasis", json!({})),
            NodeKind::Strong => ("Strong", json!({})),
            NodeKind::ThematicBreak => ("ThematicBreak", json!({})),
            NodeKind::Table => ("Table", json!({})),
            NodeKind::TableHead => ("TableHead", json!({})),
            NodeKind::TableRow => ("TableRow", json!({})),
            NodeKind::TableCell => ("TableCell", json!({})),
            NodeKind::HtmlBlock => ("HtmlBlock", json!({})),
            NodeKind::FootnoteDefinition(label) => ("FootnoteDefinition", json!({"label": label})),
            NodeKind::FootnoteReference(label) => ("FootnoteReference", json!({"label": label})),
            NodeKind::Html(_) | NodeKind::InlineHtml(_) => ("Html", json!({})),
            NodeKind::JsxBlock(element) | NodeKind::InlineJsx(element) => ("Jsx", json!({"name": element.name})),
            NodeKind::ExpressionBlock(_) | NodeKind::InlineExpression(_) => ("Expression", json!({})),
            NodeKind::Esm(_) => ("Esm", json!({})),
        };
        let span = node.span();
        let evidence = document.resolve_evidence(span.clone());
        let utf16 = if evidence.is_ok() { vec![json!({"start": offsets[span.start], "end": offsets[span.end]})] } else { vec![] };
        Some(json!({
            "id": format!("node:{index}"), "kind": format!("markdown/{kind}"),
            "label": document.source_text(span.clone()).unwrap_or("").trim(),
            "origin": "Markdown parser", "status": "parsed", "verification": "not_applicable", "error": null,
            "parent": node.parent().filter(|parent| *parent != document.root()).map(|parent| format!("node:{parent}")),
            "properties": properties, "spans": [span], "utf16": utf16, "evidence": [evidence],
        }))
    }).collect();
    json!({"extraction": "present", "scope": "Markdown structure from the parser, including headings, links, images, lists, and code. Source ranges include syntax delimiters. Claim suppression applies only to claim candidates.", "suppressed_candidates": 0, "errors": [], "concepts": concepts})
}
