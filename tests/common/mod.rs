//! Explicit full-suite composition for integration tests.
#![allow(
    dead_code,
    reason = "each integration binary uses a subset of these helpers"
)]

use omnicaliber_core::{rule_definition::Registry, rules::Rule};

pub(crate) fn registry() -> &'static Registry {
    static REGISTRY: std::sync::OnceLock<Registry> = std::sync::OnceLock::new();
    REGISTRY.get_or_init(|| {
        Registry::new(
            omnicaliber_core::rules::suite()
                .into_iter()
                .chain(rules_standard::suite())
                .chain(rules_unslop::suite()),
        )
        .unwrap_or_else(|error| panic!("invalid test suite: {error}"))
    })
}

pub(crate) fn rule(id: &str, options: serde_json::Value) -> Rule {
    registry()
        .configure(id, options)
        .unwrap_or_else(|error| panic!("invalid test rule {id}: {error}"))
}

pub(crate) fn frequency(maximum: f64) -> Result<Rule, String> {
    registry().configure(
        "omnicaliber/em-dash-frequency",
        serde_json::json!({"max_per_1000_words": maximum}),
    )
}

pub(crate) fn html(rule: rules_standard::evaluation::html::HtmlRule) -> Rule {
    use rules_standard::evaluation::html::HtmlRule;
    let options = match rule {
        HtmlRule::TitleLength(limit) | HtmlRule::DescriptionLength(limit) => {
            serde_json::json!({"max_chars": limit.maximum()})
        }
        _ => serde_json::json!({}),
    };
    self::rule(rule.id(), options)
}

pub(crate) fn email(rule: rules_standard::evaluation::email::EmailRule) -> Rule {
    self::rule(rule.id(), serde_json::json!({}))
}
