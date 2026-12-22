//! Shared terminology evaluation, with adapter-approved source replacements.
use omnicaliber_core::{
    artifacts::{
        prose::{Occurrence, ProseError, ProseView},
        text::ProseArtifact,
    },
    execution::{
        Finding, RelatedLocation,
        fix::{Edit, Fix, FixSafety},
    },
    finding_management::suppressions::Suppressions,
};

pub(crate) struct PreferredTerms;

struct CompiledPreferredTerms {
    policy: PreferredTermsOptions,
    patterns: Vec<(regex::Regex, String)>,
}

impl CompiledPreferredTerms {
    fn check(
        &self,
        document: &dyn ProseArtifact,
        prose: &ProseView,
        _occurrences: &[Occurrence],
        suppressions: &Suppressions,
    ) -> Result<Vec<Finding>, ProseError> {
        let policy = &self.policy;
        let patterns = &self.patterns;
        let selection = policy.scope.select(document, prose)?;
        let mut matches = Vec::new();
        for (pattern, replacement) in patterns {
            let mut start = 0;
            while let Some(found) = pattern.find_at(prose.text(), start) {
                if selection.occurrence(found.range())?.is_some() {
                    matches.push((found.range(), replacement));
                }
                // Keep overlapping candidates: an earlier, different mapping may
                // consume the first occurrence but leave the next one eligible.
                start = found.start()
                    + prose.text()[found.start()..]
                        .chars()
                        .next()
                        .map_or(1, char::len_utf8);
            }
        }
        matches.sort_by(|(a, _), (b, _)| a.start.cmp(&b.start).then(b.end.cmp(&a.end)));
        let mut end = 0;
        let mut findings = Vec::new();
        let mut replacements = Vec::new();
        for (range, replacement) in matches {
            if range.start < end {
                continue;
            }
            end = range.end;
            let occurrence = prose.occurrence(range.clone())?;
            let span = occurrence.spans[0].clone();
            if suppressions.suppressed(document, "omnicaliber/preferred-terms", span.start) {
                continue;
            }
            replacements.push((range.clone(), replacement.as_str()));
            findings.push(Finding {
                rule_id: omnicaliber_core::rule_id::RuleId::from_static(
                    "omnicaliber/preferred-terms",
                ),
                finding_code: None,
                reference_type: None,
                structured: None,
                message: format!("Use {replacement:?} instead of {:?}.", &prose.text()[range]),
                span,
                related: occurrence.spans[1..]
                    .iter()
                    .cloned()
                    .map(RelatedLocation::SameArtifact)
                    .collect(),
                frequency: None,
                confidence: None,
                fix: None,
            });
        }
        if replacements.is_empty() {
            return Ok(findings);
        }
        let approved = document.prose_replacements(&replacements);
        if approved.len() != replacements.len() {
            return Ok(findings);
        }
        let mut first = None;
        let mut edits = Vec::new();
        for (index, ((range, _), replacement)) in replacements.iter().zip(approved).enumerate() {
            if let Some(replacement) = replacement {
                let Some(span) = prose.edit_target(range.clone()) else {
                    return Ok(findings);
                };
                first.get_or_insert(index);
                edits.push(Edit { span, replacement });
            }
        }
        // Approval proves the combined edit. Keep it atomic when an editor selects
        // a quick fix or the engine defers a conflict with another rule.
        if let Some(index) = first {
            if edits.len() > 1 {
                findings[index].message.push_str(
                    " This fix applies all eligible preferred-term replacements in this document.",
                );
            }
            findings[index].fix = Some(Fix {
                safety: FixSafety::Unsafe,
                edits,
            });
        }
        Ok(findings)
    }
}

use omnicaliber_core::{
    execution::rule_executor::PreparedProse,
    rule_definition::{Metadata, ProseCheck, RuleDefinition},
    rules::CheckResult,
};
use std::sync::Arc;

use std::collections::BTreeMap;

use regex::{Regex, RegexBuilder};
use serde::Deserialize;

/// Scoped terminology policy. Replacements are literal, with no case transfer.
#[derive(Clone, Debug, Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PreferredTermsOptions {
    /// Disallowed spelling to preferred spelling.
    pub terms: BTreeMap<String, String>,
    /// Structural input selection; omitted means all eligible prose.
    #[serde(default)]
    pub scope: omnicaliber_core::artifacts::scopes::ProseScope,
    /// Match case exactly; defaults to Unicode case-insensitive matching.
    #[serde(default)]
    pub case_sensitive: bool,
    /// Require Unicode regex word boundaries on both ends.
    #[serde(default = "yes")]
    pub whole_words: bool,
    /// Exact mapping keys to exempt, under the configured case policy.
    #[serde(default)]
    pub allow: Vec<String>,
}

impl Default for PreferredTermsOptions {
    fn default() -> Self {
        Self {
            terms: BTreeMap::new(),
            scope: omnicaliber_core::artifacts::scopes::ProseScope::default(),
            case_sensitive: false,
            whole_words: true,
            allow: Vec::new(),
        }
    }
}

const fn yes() -> bool {
    true
}

impl PreferredTermsOptions {
    /// Compile literal patterns, rejecting ambiguous keys and nonterminal replacements.
    ///
    /// # Errors
    /// Rejects empty terms, equivalent keys, and replacements that match any active key.
    pub fn compile(&self) -> Result<Vec<(Regex, String)>, String> {
        self.scope
            .validate()
            .map_err(|error| format!("scope: {error}"))?;
        if self.terms.is_empty() {
            return Err("terms: mappings must be nonempty".into());
        }
        if self.allow.iter().any(|term| term.trim().is_empty()) {
            return Err("allow: entries must be nonempty".into());
        }
        let literal = |term: &str, whole: bool| {
            let escaped = regex::escape(term);
            RegexBuilder::new(&if whole {
                format!(r"\b(?:{escaped})\b")
            } else {
                escaped
            })
            .case_insensitive(!self.case_sensitive)
            .build()
            .map_err(|error| error.to_string())
        };
        let mut compiled = Vec::new();
        let keys: Vec<_> = self.terms.keys().collect();
        for (index, term) in keys.iter().enumerate() {
            let replacement = &self.terms[*term];
            if term.trim().is_empty() || replacement.trim().is_empty() {
                return Err("terms: keys and replacements must be nonempty".into());
            }
            let exact = RegexBuilder::new(&format!(r"\A(?:{})\z", regex::escape(term)))
                .case_insensitive(!self.case_sensitive)
                .build()
                .map_err(|error| error.to_string())?;
            if keys[index + 1..].iter().any(|other| exact.is_match(other)) {
                return Err(format!("terms: equivalent mapping keys: {term}"));
            }
            if !self.allow.iter().any(|allowed| exact.is_match(allowed)) {
                compiled.push((literal(term, self.whole_words)?, replacement.clone()));
            }
        }
        for (_, replacement) in &compiled {
            if compiled
                .iter()
                .any(|(pattern, _)| pattern.is_match(replacement))
            {
                return Err(format!(
                    "terms: replacement {replacement:?} triggers a mapping (chains and cycles are unsupported)"
                ));
            }
        }
        Ok(compiled)
    }
}

#[derive(Clone, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Options {
    #[serde(flatten)]
    preferred_terms: PreferredTermsOptions,
    #[serde(skip)]
    compiled: Option<Vec<(regex::Regex, String)>>,
}
impl ProseCheck for CompiledPreferredTerms {
    fn evaluate(
        &self,
        document: &dyn ProseArtifact,
        prose: &ProseView,
        occurrences: &[Occurrence],
        suppressions: &Suppressions,
    ) -> CheckResult {
        match self.check(document, prose, occurrences, suppressions) {
            Ok(findings) => omnicaliber_core::rules::CheckResult {
                findings,
                ..Default::default()
            },
            Err(error) => omnicaliber_core::rules::CheckResult {
                errors: vec![error.to_string().into()],
                ..Default::default()
            },
        }
    }
}

omnicaliber_core::rule_definition!(PreferredTerms);
impl RuleDefinition for PreferredTerms {
    const STABLE: bool = true;
    const GUIDANCE: Option<&'static str> =
        Some("Use the preferred terms in the configured glossary.");
    type Options = Options;
    type Prepared = PreparedProse;
    fn metadata() -> Metadata {
        Metadata {
            id: omnicaliber_core::rule_id::RuleId::from_static("omnicaliber/preferred-terms"),
            docs: omnicaliber_core::rules::catalog::RuleDoc {
                summary: "Prose contains a configured disallowed term.",
                rationale: "Explicit terminology mappings keep project wording consistent.",
                fix: "Use the configured preferred wording. Exact source replacements require unsafe-fixes.",
                limitations: &[omnicaliber_core::rules::catalog::MARKDOWN_PROSE_LIMITATION],
            },
            analysis: omnicaliber_core::rules::catalog::Analysis::Prose,
            services: omnicaliber_core::rule_services::RuleServices::NONE,
            fix_safety: Some(omnicaliber_core::execution::fix::FixSafety::Unsafe),
            severity: omnicaliber_core::severity::Severity::Warning,
            locality: omnicaliber_core::rules::Locality::Document,
            confidence_threshold: None,
            supports_confidence_threshold: false,
            available_in_browser: true,
            supports_comment_bodies: true,
            on_by_default: false,
            semantics: "1".into(),
        }
    }
    fn validate(options: &mut Self::Options) -> Result<(), String> {
        options.compiled = Some(options.preferred_terms.compile()?);
        Ok(())
    }
    fn prepare(options: Self::Options) -> Result<Self::Prepared, String> {
        Ok(PreparedProse(Arc::new(CompiledPreferredTerms {
            policy: options.preferred_terms,
            patterns: options
                .compiled
                .ok_or("terminology options were not validated")?,
        })))
    }
}

impl PreferredTermsOptions {
    /// Build a typed terminology rule using the same semantic validator as JSON configuration.
    ///
    /// # Errors
    /// Rejects empty/equivalent terms, replacement chains, and invalid scope settings.
    pub fn into_rule(self) -> Result<omnicaliber_core::rules::Rule, String> {
        omnicaliber_core::rule_definition::configure_typed::<PreferredTerms>(Options {
            preferred_terms: self,
            compiled: None,
        })
    }
}
