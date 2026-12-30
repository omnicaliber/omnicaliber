use super::{DocumentType, DocumentationPolicy, counting, finding};
use omnicaliber_core::{
    artifacts::markdown::{Document, NodeKind, ProseError, ProseView},
    artifacts::prose::ProseBuilder,
    execution::Finding,
    ordering::{Check, Observation, Proposition, Trace},
};
use std::{collections::BTreeMap, ops::Range};

pub(super) struct Block {
    pub view: ProseView,
    pub heading: bool,
    pub section: String,
    pub ordered: bool,
}
/// Retain block and literal boundaries that the generic prose projection omits.
pub(super) fn blocks(document: &Document<'_>) -> Result<Vec<Block>, ProseError> {
    let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (index, node) in document.nodes().iter().enumerate() {
        if !matches!(
            node.kind(),
            NodeKind::Text(_)
                | NodeKind::Code(_)
                | NodeKind::InlineExpression(_)
                | NodeKind::SoftBreak
                | NodeKind::HardBreak
        ) {
            continue;
        }
        let mut parent = node.parent();
        let mut block = None;
        let mut excluded = false;
        while let Some(id) = parent {
            let ancestor = &document.nodes()[id];
            excluded |= ancestor.kind().excludes_text();
            if block.is_none()
                && matches!(
                    ancestor.kind(),
                    NodeKind::Paragraph
                        | NodeKind::TableCell
                        | NodeKind::Item
                        | NodeKind::Heading(_)
                )
            {
                block = Some(id);
            }
            parent = ancestor.parent();
        }
        if !excluded && let Some(block) = block {
            groups.entry(block).or_default().push(index);
        }
    }
    let mut result = Vec::new();
    let mut section = String::new();
    for (id, children) in groups {
        let mut view = ProseBuilder::new(document.source());
        for child in children {
            let node = &document.nodes()[child];
            match node.kind() {
                NodeKind::Text(text) if !text.is_empty() => view.push(text, node.span())?,
                NodeKind::Code(_) => view.push("◊", node.span())?,
                _ => view.insert_separator(),
            }
        }
        let view = view.finish();
        let heading = matches!(document.nodes()[id].kind(), NodeKind::Heading(_));
        if heading {
            view.text().clone_into(&mut section);
        }
        let mut parent = Some(id);
        let mut ordered = false;
        while let Some(id) = parent {
            ordered |= matches!(document.nodes()[id].kind(), NodeKind::List(Some(_)));
            parent = document.nodes()[id].parent();
        }
        result.push(Block {
            view,
            heading,
            section: section.clone(),
            ordered,
        });
    }
    Ok(result)
}
pub(super) fn check(
    document: &Document<'_>,
    policy: &DocumentationPolicy,
) -> Result<Vec<Finding>, ProseError> {
    let parsed = document
        .parse_alike(document.source())
        .map_err(|_| ProseError("documentation requires valid Markdown front matter".into()))?;
    let blocks = blocks(&parsed)?;
    let mut findings = Vec::new();
    for block in &blocks {
        lexical(block, policy, &mut findings)?;
        if block.heading {
            continue;
        }
        let mode = policy
            .section_modes
            .get(&block.section)
            .copied()
            .unwrap_or(policy.mode);
        let sentences = counting::sentences(block.view.text(), policy);
        for sentence in &sentences {
            if sentence.words > mode.limit() {
                emit(
                    block,
                    sentence.range.clone(),
                    "sentence-length",
                    format!(
                        "rules 5.1/6.3 and 8.4–8.7: {} words exceed the {}-word limit",
                        sentence.words,
                        mode.limit()
                    ),
                    &mut findings,
                )?;
            }
        }
        if sentences.len() > 6 {
            emit(
                block,
                0..block.view.text().len(),
                "paragraph-length",
                format!(
                    "rule 6.6: paragraph has {} sentences; maximum is six",
                    sentences.len()
                ),
                &mut findings,
            )?;
        }
    }
    if policy.structure {
        let declared = parsed
            .front_matter()
            .and_then(|m| m.get("documentation-type"));
        let expected = serde_json::to_value(policy.document_type)
            .map_err(|_| ProseError("invalid documentation type".into()))?;
        if declared.and_then(omnicaliber_core::artifacts::markdown::FrontMatterNode::as_str)
            != expected.as_str()
        {
            findings.push(finding("document-type", declared.map_or(0..0, |n| n.span.clone()), format!("Diátaxis placement requires explicit documentation-type {expected}; declaration does not prove purpose")));
        }
        structure(&blocks, policy, &mut findings)?;
    }
    Ok(findings)
}
fn emit(
    block: &Block,
    range: Range<usize>,
    check: &'static str,
    message: String,
    findings: &mut Vec<Finding>,
) -> Result<(), ProseError> {
    let occurrence = block.view.occurrence(range)?;
    let mut item = finding(check, occurrence.spans[0].clone(), message);
    item.related = occurrence.spans[1..]
        .iter()
        .cloned()
        .map(omnicaliber_core::execution::RelatedLocation::SameArtifact)
        .collect();
    findings.push(item);
    Ok(())
}
fn lexical(
    block: &Block,
    policy: &DocumentationPolicy,
    findings: &mut Vec<Finding>,
) -> Result<(), ProseError> {
    let text = block.view.text();
    let mut excluded = Vec::new();
    let mut offset = 0;
    while offset < text.len() {
        if let Some((inside, length)) = counting::quoted(&text[offset..]) {
            if policy.exceptions.iter().any(|e| e.text == inside) {
                excluded.push(offset..offset + length);
            }
            offset += length;
        } else {
            offset += text[offset..].chars().next().map_or(1, char::len_utf8);
        }
    }
    let eligible = |offset| !excluded.iter().any(|r| r.contains(&offset));
    for (index, c) in text.char_indices().filter(|(i, _)| eligible(*i)) {
        if c == ';' {
            emit(
                block,
                index..index + 1,
                "semicolon",
                "documentation language policy prohibits semicolons in prose".into(),
                findings,
            )?;
        }
    }
    for (range, word) in counting::words(text).filter(|(range, _)| eligible(range.start)) {
        let lower = word.to_lowercase().replace('’', "'");
        let contraction = ["n't", "'re", "'ve", "'ll", "'m", "'d"]
            .iter()
            .any(|suffix| lower.ends_with(suffix))
            || [
                "it's", "that's", "there's", "here's", "what's", "who's", "where's", "when's",
                "why's", "how's", "let's", "he's", "she's", "i'd", "you'd", "he'd", "she'd",
                "we'd", "they'd",
            ]
            .contains(&lower.as_str());
        if contraction {
            emit(
                block,
                range.clone(),
                "contraction",
                "documentation language policy prohibits contractions".into(),
                findings,
            )?;
        }
        if let Some(dictionary) = &policy.dictionary {
            let approved = dictionary
                .entries
                .iter()
                .chain(&policy.technical_terms)
                .any(|entry| {
                    entry.spelling.eq_ignore_ascii_case(word)
                        || phrase_contains(text, &range, &entry.spelling)
                });
            if !approved && word.chars().any(char::is_alphabetic) {
                emit(
                    block,
                    range,
                    "vocabulary-spelling",
                    format!(
                        "word {word:?} has no supplied approved form; spelling review does not establish meaning or part of speech"
                    ),
                    findings,
                )?;
            }
        }
    }
    Ok(())
}
fn phrase_contains(text: &str, word: &Range<usize>, phrase: &str) -> bool {
    text.match_indices(phrase).any(|(start, matched)| {
        start <= word.start
            && start + matched.len() >= word.end
            && (start == 0
                || text[..start]
                    .chars()
                    .next_back()
                    .is_none_or(|c| !c.is_alphanumeric()))
            && text[start + matched.len()..]
                .chars()
                .next()
                .is_none_or(|c| !c.is_alphanumeric())
    })
}
fn structure(
    blocks: &[Block],
    policy: &DocumentationPolicy,
    findings: &mut Vec<Finding>,
) -> Result<(), ProseError> {
    let roles: &[&str] = match policy.document_type {
        DocumentType::Tutorial => &["prerequisites", "example", "actions", "results"],
        DocumentType::HowTo => &["prerequisites", "actions", "results"],
        DocumentType::Reference | DocumentType::Explanation => &["scope"],
        DocumentType::Navigation => &["tutorials", "how-to", "reference", "explanation"],
        DocumentType::Technical => &[],
    };
    let anchor = blocks
        .iter()
        .find_map(|b| b.view.occurrence(0..b.view.text().len()).ok())
        .map_or(0..0, |o| o.spans[0].clone());
    let mut events = Vec::new();
    for &role in roles {
        let selected = policy.roles.get(role);
        let first = blocks.iter().find(|b| {
            !b.heading
                && Some(&b.section) == selected
                && !b.view.text().trim().is_empty()
                && (role != "actions"
                    || policy.document_type != DocumentType::Tutorial
                    || b.ordered)
        });
        if let Some(block) = first {
            let occurrence = block.view.occurrence(0..block.view.text().len())?;
            events.push(Observation::anonymous(
                Proposition::new(role),
                occurrence.spans[0].clone(),
            ));
        } else {
            findings.push(finding("document-structure", anchor.clone(), format!("Diátaxis {:?}: missing nonempty declared {role} section{}; headings alone do not establish purpose", policy.document_type, if role == "actions" { " with required actions" } else { "" })));
        }
    }
    if matches!(
        policy.document_type,
        DocumentType::Tutorial | DocumentType::HowTo
    ) {
        events.sort_by_key(|event| event.span.start);
        let trace = Trace::ordered(events).complete(true);
        for (before, after) in [("prerequisites", "actions"), ("actions", "results")] {
            if policy.roles.get(before) == policy.roles.get(after)
                || ![before, after].iter().all(|role| {
                    trace
                        .observations()
                        .iter()
                        .any(|e| e.proposition.as_str() == *role)
                })
            {
                continue;
            }
            let pair = (Proposition::new(before), Proposition::new(after));
            let check = if before == "actions" {
                Check::response(pair.0, pair.1)
            } else {
                Check::precedence(pair.0, pair.1)
            };
            for violation in check.evaluate(&trace).violations {
                findings.push(finding(
                    "document-structure",
                    violation.span.unwrap_or_else(|| anchor.clone()),
                    format!("Put {before} before {after}."),
                ));
            }
        }
    }
    Ok(())
}
