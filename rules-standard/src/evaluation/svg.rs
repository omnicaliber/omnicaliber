//! SVG structural rule evaluators.
use omnicaliber_core::{
    artifacts::svg::{Document, NAMESPACE},
    execution::Finding,
    finding_management::suppressions::Suppressions,
};
use std::collections::BTreeMap;
fn check_markup(
    document: &Document<'_>,
    suppressions: &Suppressions,
    check: impl FnOnce(&Markup, &mut dyn FnMut(&'static str, &str, std::ops::Range<usize>)),
) -> omnicaliber_core::rules::CheckResult {
    let markup = Markup::gather(document);
    let mut findings = Vec::new();
    check(&markup, &mut |rule_id, message, span| {
        if !suppressions.suppressed(document, rule_id, span.start) {
            findings.push(Finding {
                rule_id: omnicaliber_core::rule_id::RuleId::from_static(rule_id),
                finding_code: None,
                reference_type: None,
                structured: None,
                message: message.into(),
                span,
                related: Vec::new(),
                frequency: None,
                confidence: None,
                fix: None,
            });
        }
    });
    omnicaliber_core::rules::CheckResult {
        findings,
        ..omnicaliber_core::rules::CheckResult::default()
    }
}

/// Evaluate view-box declarations over shared SVG markup facts.
#[must_use]
pub fn viewbox(
    document: &Document<'_>,
    suppressions: &Suppressions,
) -> omnicaliber_core::rules::CheckResult {
    check_markup(document, suppressions, |markup, emit| {
        if !markup.root_has_viewbox {
            emit(
                "omnicaliber/svg-viewbox",
                "Add a viewBox to define the drawing's scalable coordinate system.",
                markup.root_start..markup.root_start + 1,
            );
        }
        for (range, valid) in &markup.viewboxes {
            if !valid {
                emit(
                    "omnicaliber/svg-viewbox",
                    "Use four finite viewBox numbers with positive width and height.",
                    range.clone(),
                );
            }
        }
    })
}

/// Evaluate SVG identity uniqueness.
#[must_use]
pub fn unique_ids(
    document: &Document<'_>,
    suppressions: &Suppressions,
) -> omnicaliber_core::rules::CheckResult {
    check_markup(document, suppressions, |markup, emit| {
        for range in &markup.duplicate_ids {
            emit(
                "omnicaliber/svg-unique-ids",
                "Use a unique ID within this SVG document.",
                range.clone(),
            );
        }
    })
}

/// Evaluate aspect-ratio declarations and their view-box prerequisites.
#[must_use]
pub fn aspect_ratio(
    document: &Document<'_>,
    suppressions: &Suppressions,
) -> omnicaliber_core::rules::CheckResult {
    check_markup(document, suppressions, |markup, emit| {
        for aspect in &markup.aspect_ratios {
            if !aspect.valid {
                emit(
                    "omnicaliber/svg-aspect-ratio",
                    "Use a valid preserveAspectRatio alignment and optional meet or slice.",
                    aspect.range.clone(),
                );
            } else if aspect.needs_viewbox {
                emit(
                    "omnicaliber/svg-aspect-ratio",
                    "preserveAspectRatio needs a viewBox on this element (except image).",
                    aspect.range.clone(),
                );
            }
        }
    })
}

/// A `preserveAspectRatio` value found on an SVG-namespace element.
struct AspectRatio {
    /// Source span of the attribute value.
    range: std::ops::Range<usize>,
    /// Whether the value parses as a valid alignment and optional meet/slice.
    valid: bool,
    /// Whether the element still lacks a `viewBox` the valid value requires
    /// (every element except `image`).
    needs_viewbox: bool,
}

/// Facts collected in one pass over the parsed SVG so each markup rule evaluates
/// its own policy without re-walking the tree. The adapter owns parsing; the
/// rules own policy, as in [ADR 0005](../../../docs/decisions/0005-shared-prose-capabilities.md).
struct Markup {
    /// Whether the root element carries a `viewBox`.
    root_has_viewbox: bool,
    /// Start offset used to anchor a missing-root-`viewBox` finding.
    root_start: usize,
    /// Each SVG-namespace `viewBox` attribute: its span and whether it is valid.
    viewboxes: Vec<(std::ops::Range<usize>, bool)>,
    /// Spans of `id` values that repeat an earlier one, in document order.
    duplicate_ids: Vec<std::ops::Range<usize>>,
    /// Each SVG-namespace `preserveAspectRatio` attribute.
    aspect_ratios: Vec<AspectRatio>,
}

impl Markup {
    fn gather(document: &Document<'_>) -> Self {
        let root = document.tree().root_element();
        let mut markup = Self {
            root_has_viewbox: root.attribute("viewBox").is_some(),
            root_start: root.range().start,
            viewboxes: Vec::new(),
            duplicate_ids: Vec::new(),
            aspect_ratios: Vec::new(),
        };
        let mut ids = BTreeMap::new();
        for node in document
            .tree()
            .descendants()
            .filter(roxmltree::Node::is_element)
        {
            // `id` uniqueness spans the whole document, so it is checked before
            // the SVG-namespace gate that the layout attributes below apply.
            if let Some(id) = node.attribute_node("id")
                && ids.insert(id.value(), id.range()).is_some()
            {
                markup.duplicate_ids.push(id.range());
            }
            if node.tag_name().namespace() != Some(NAMESPACE) {
                continue;
            }
            if let Some(value) = node.attribute_node("viewBox") {
                markup
                    .viewboxes
                    .push((value.range(), valid_viewbox(value.value())));
            }
            if let Some(value) = node.attribute_node("preserveAspectRatio") {
                markup.aspect_ratios.push(AspectRatio {
                    range: value.range(),
                    valid: valid_aspect_ratio(value.value()),
                    needs_viewbox: node.tag_name().name() != "image"
                        && node.attribute("viewBox").is_none(),
                });
            }
        }
        markup
    }
}

fn valid_viewbox(value: &str) -> bool {
    static PATTERN: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        let number = r"([+-]?(?:[0-9]+(?:\.[0-9]*)?|\.[0-9]+)(?:[eE][+-]?[0-9]+)?)";
        let separator = r"(?:[ \t\r\n]+,?[ \t\r\n]*|,[ \t\r\n]*)";
        regex::Regex::new(&format!(r"^[ \t\r\n]*{number}{separator}{number}{separator}{number}{separator}{number}[ \t\r\n]*$"))
            .unwrap_or_else(|error| panic!("invalid viewBox grammar: {error}"))
    });
    PATTERN.captures(value).is_some_and(|captures| {
        (1..=4).all(|index| {
            captures[index]
                .parse::<f64>()
                .is_ok_and(|number| number.is_finite() && (index < 3 || number > 0.0))
        })
    })
}

fn valid_aspect_ratio(value: &str) -> bool {
    static PATTERN: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"^[ \t\r\n]*(?:defer[ \t\r\n]+)?(?:none|x(?:Min|Mid|Max)Y(?:Min|Mid|Max))(?:[ \t\r\n]+(?:meet|slice))?[ \t\r\n]*$")
            .unwrap_or_else(|error| panic!("invalid preserveAspectRatio grammar: {error}"))
    });
    PATTERN.is_match(value)
}
