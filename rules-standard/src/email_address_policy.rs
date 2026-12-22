//! Definition and configuration for `omnicaliber/email-address-policy`.
use crate::evaluation::email_address_policy::Policy;
use omnicaliber_core::execution::rule_executor::PreparedEmailAddresses;
use omnicaliber_core::rule_definition::{Metadata, RuleDefinition};

/// The addresses that documents may use. At least one list is required.
#[derive(Clone, Debug, Default, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Options {
    /// The only addresses that documents may use. An entry is a domain
    /// (`acme.com`), all its subdomains (`*.acme.com`), or one address
    /// (`help@acme.com`). Without this list, every address that the denylist
    /// doesn't match is allowed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1))]
    pub allowlist: Option<Vec<String>>,
    /// Addresses that documents must not use, even when the allowlist matches
    /// them. Entries have the same forms.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1))]
    pub denylist: Option<Vec<String>>,
    /// Also check addresses in inline code and code blocks.
    #[serde(default)]
    pub include_code: bool,
}

pub(crate) struct Definition;
omnicaliber_core::rule_definition!(Definition);
impl RuleDefinition for Definition {
    const STABLE: bool = true;
    type Options = Options;
    type Prepared = PreparedEmailAddresses;
    fn metadata() -> Metadata {
        Metadata {
            id: omnicaliber_core::rule_id::RuleId::from_static("omnicaliber/email-address-policy"),
            docs: omnicaliber_core::rules::catalog::RuleDoc {
                summary: "An email address matches the `denylist`, or an `allowlist` is set and the address doesn't match it.",
                rationale: "A personal, retired, or mistyped address sends readers to the wrong place, or to nobody.",
                fix: "Replace the address with one that the policy allows, or add it to the `allowlist`.",
                limitations: &[
                    "An address that matches both lists is reported. The `denylist` always wins.",
                    "`acme.com` doesn't match subdomains, and `*.acme.com` doesn't match `acme.com`. List both to cover both.",
                    "Addresses in code are skipped unless `include_code` is true.",
                    "The rule doesn't check that a mailbox or domain exists.",
                    "These aren't found: an address spelled out in words, such as `name at example.com`; one with characters outside ASCII, unless a link points to it; and one inside another URL.",
                    "Addresses in hidden HTML, comments, link titles, and HTML attributes or component props other than `href` aren't checked. Neither are those in HTML elements such as `title`, `textarea`, `iframe`, and `noscript`.",
                    "In Markdown and MDX, the rule checks only the frontmatter strings selected by `structured.front_matter_fields`. The default selection is empty.",
                ],
            },
            analysis: omnicaliber_core::rules::catalog::Analysis::EmailAddresses,
            services: omnicaliber_core::rule_services::RuleServices::NONE,
            fix_safety: None,
            severity: omnicaliber_core::severity::Severity::Error,
            locality: omnicaliber_core::rules::Locality::Document,
            confidence_threshold: None,
            supports_confidence_threshold: false,
            available_in_browser: true,
            supports_comment_bodies: false,
            on_by_default: false,
            semantics: "1".into(),
        }
    }

    fn validate(options: &mut Self::Options) -> Result<(), String> {
        Policy::new(options).map(|_| ())
    }
    fn prepare(options: Self::Options) -> Result<Self::Prepared, String> {
        Ok(crate::evaluation::adapters::email_addresses(Policy::new(
            &options,
        )?))
    }
}

/// Build this rule from typed settings using its registered validator.
///
/// # Errors
/// Rejects invalid settings or an unavailable execution stage.
pub fn build(options: Options) -> Result<omnicaliber_core::rules::Rule, String> {
    omnicaliber_core::rule_definition::configure_typed::<Definition>(options)
}
