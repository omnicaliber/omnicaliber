//! Static HTML SEO policies over source-backed structure and decoded fields.

use super::text::CharacterLimit;
use omnicaliber_core::{
    artifacts::html::{Document, structure::Element},
    execution::Finding,
    finding_management::suppressions::Suppressions,
};

/// HTML-specific policy selection. Extraction belongs to the HTML adapter.
#[derive(Clone, Copy, Debug)]
pub enum HtmlRule {
    /// Report explicit empty or hash-only link destinations.
    PlaceholderLink,
    /// Require at least one nonempty title, reporting empty titles too.
    TitleRequired,
    /// Reject additional titles in head.
    TitleSingle,
    /// Limit each nonempty title's decoded character count.
    TitleLength(CharacterLimit),
    /// Require a nonempty description content attribute.
    DescriptionRequired,
    /// Reject additional description meta elements.
    DescriptionSingle,
    /// Limit each nonempty description's decoded character count.
    DescriptionLength(CharacterLimit),
    /// Require an alt attribute, allowing an empty decorative alternative.
    ImageAlt,
}

impl HtmlRule {
    /// Stable identifier for configuration, suppressions, and findings.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::PlaceholderLink => "omnicaliber/html-placeholder-link",
            Self::TitleRequired => "omnicaliber/html-title-required",
            Self::TitleSingle => "omnicaliber/html-title-single",
            Self::TitleLength(_) => "omnicaliber/html-title-length",
            Self::DescriptionRequired => "omnicaliber/html-description-required",
            Self::DescriptionSingle => "omnicaliber/html-description-single",
            Self::DescriptionLength(_) => "omnicaliber/html-description-length",
            Self::ImageAlt => "omnicaliber/html-img-alt",
        }
    }
}
impl HtmlRule {
    /// Evaluate this policy against the prepared source and shared suppressions.
    #[must_use]
    pub fn check(
        self,
        document: &Document<'_>,
        suppressions: &Suppressions,
    ) -> omnicaliber_core::rules::CheckResult {
        let elements: Vec<_> = document.structure().elements().collect();
        let titles: Vec<_> = elements
            .iter()
            .copied()
            .filter(|element| element.is_html("title") && element.parent_is_html("head"))
            .collect();
        let descriptions: Vec<_> = elements
            .iter()
            .copied()
            .filter(|element| {
                element.is_html("meta")
                    && element.parent_is_html("head")
                    && element
                        .attribute("name")
                        .is_some_and(|value| value.text.eq_ignore_ascii_case("description"))
            })
            .collect();
        let anchor = elements
            .iter()
            .find(|element| element.is_html("head"))
            .and_then(|element| element.span())
            .map_or(0, |span| span.start);
        let mut findings = Vec::new();
        let mut emit = |message: String, span: std::ops::Range<usize>| {
            if !suppressions.suppressed(document, self.id(), span.start) {
                findings.push(Finding {
                    rule_id: omnicaliber_core::rule_id::RuleId::from_static(self.id()),
                    finding_code: None,
                    reference_type: None,
                    structured: None,
                    message,
                    span,
                    related: Vec::new(),
                    frequency: None,
                    confidence: None,
                    fix: None,
                });
            }
        };
        self.evaluate(&elements, &titles, &descriptions, anchor, &mut emit);
        omnicaliber_core::rules::CheckResult {
            findings,
            ..omnicaliber_core::rules::CheckResult::default()
        }
    }
}

fn field(element: Element<'_>) -> Option<omnicaliber_core::artifacts::text::TextField> {
    if element.is_html("title") {
        Some(element.text())
    } else {
        element.attribute("content")
    }
}

impl HtmlRule {
    /// Emit this policy's findings over the extracted structure: the rule is its
    /// own evaluator, so `lint` dispatches by looping over selected rules rather
    /// than matching them against a central table (internal/161).
    fn evaluate(
        self,
        elements: &[Element<'_>],
        titles: &[Element<'_>],
        descriptions: &[Element<'_>],
        anchor: usize,
        emit: &mut impl FnMut(String, std::ops::Range<usize>),
    ) {
        match self {
            HtmlRule::TitleRequired | HtmlRule::DescriptionRequired => {
                let (selected, label) = if matches!(self, HtmlRule::TitleRequired) {
                    (titles, "title")
                } else {
                    (descriptions, "meta description")
                };
                if selected.is_empty() {
                    emit(format!("Add a nonempty {label} in head."), anchor..anchor);
                }
                for element in selected {
                    let value = field(*element);
                    if value
                        .as_ref()
                        .is_none_or(|value| value.text.trim().is_empty())
                    {
                        emit(
                            format!("Use nonempty {label} text."),
                            value
                                .and_then(|value| value.span)
                                .or_else(|| element.span())
                                .unwrap_or(anchor..anchor),
                        );
                    }
                }
            }
            HtmlRule::TitleSingle | HtmlRule::DescriptionSingle => {
                let selected = if matches!(self, HtmlRule::TitleSingle) {
                    titles
                } else {
                    descriptions
                };
                for element in selected.iter().skip(1) {
                    emit(
                        "Use only one matching metadata element in head.".into(),
                        element.span().unwrap_or(anchor..anchor),
                    );
                }
            }
            HtmlRule::TitleLength(policy) | HtmlRule::DescriptionLength(policy) => {
                let selected = if matches!(self, HtmlRule::TitleLength(_)) {
                    titles
                } else {
                    descriptions
                };
                for element in selected {
                    if let Some(value) = field(*element) {
                        let count = policy.measure(&value.text);
                        if !value.text.trim().is_empty() && count > policy.maximum() {
                            emit(
                                format!(
                                    "Text has {count} characters; the configured maximum is {}. This is an editorial limit, not a search-engine limit.",
                                    policy.maximum()
                                ),
                                value
                                    .span
                                    .or_else(|| element.span())
                                    .unwrap_or(anchor..anchor),
                            );
                        }
                    }
                }
            }
            HtmlRule::PlaceholderLink => {
                for element in elements {
                    if element.is_html("a")
                        && !element.hidden()
                        && let Some(value) = element.attribute("href")
                        && matches!(value.text.trim(), "" | "#")
                    {
                        emit(
                        "Link destination is empty or #; supply a destination, or use a button for an action. Intentional page-top links may be suppressed.".into(),
                        value.span.or_else(|| element.span()).unwrap_or(0..0),
                    );
                    }
                }
            }
            HtmlRule::ImageAlt => {
                for element in elements {
                    if element.is_html("img")
                        && !element.hidden()
                        && element.attribute("alt").is_none()
                    {
                        emit(
                            "Add an alt attribute; use an empty value for a decorative image."
                                .into(),
                            element.span().unwrap_or(0..0),
                        );
                    }
                }
            }
        }
    }
}
