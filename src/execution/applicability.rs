//! Runner support for the analyses declared by built-in rules.
use crate::rules::{Rule, catalog::Analysis};

use crate::formats::InputKind;

/// Execution capabilities offered by a particular entry point.
#[derive(Clone, Copy, Debug)]
pub struct Runner {
    input: InputKind,
    asynchronous: bool,
}

/// An explicitly selected check cannot run with the supplied capabilities.
#[derive(Clone, Debug)]
pub struct ApplicabilityError {
    /// Selected rule.
    pub rule: crate::rule_id::RuleId,
    /// Static explanation, also usable by synchronous prose APIs.
    pub reason: &'static str,
}
impl std::fmt::Display for ApplicabilityError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.reason.starts_with("does not") {
            write!(f, "{} {}", self.rule.as_str(), self.reason)
        } else {
            f.write_str(self.reason)
        }
    }
}
impl std::error::Error for ApplicabilityError {}

impl Runner {
    /// Runner restricted to local checks.
    #[must_use]
    pub const fn synchronous(input: InputKind) -> Self {
        Self {
            input,
            asynchronous: false,
        }
    }

    /// Runner able to await remote checks where the format supports them.
    #[must_use]
    pub const fn asynchronous(input: InputKind) -> Self {
        Self {
            input,
            asynchronous: true,
        }
    }

    /// Whether this runner can provide the rule's analysis and execution needs.
    #[must_use]
    pub fn supports(self, rule: &crate::rule_definition::Metadata) -> bool {
        self.input.analyses().contains(&rule.analysis())
            && (!rule.requires_provider()
                || (self.asynchronous
                    && !matches!(
                        self.input,
                        InputKind::Html | InputKind::Email | InputKind::Pdf
                    )))
    }

    fn supports_executor(self, executor: &super::rule_executor::Executor) -> bool {
        use super::rule_executor::Executor;
        if executor.asynchronous() && !self.asynchronous {
            return false;
        }
        match self.input {
            InputKind::Markdown => matches!(
                executor,
                Executor::Prose(_)
                    | Executor::AsyncProse(_)
                    | Executor::Headings(_)
                    | Executor::EmailAddresses(_)
                    | Executor::Markdown(_)
                    | Executor::AsyncMarkdown(_)
                    | Executor::SuppressionFinalizer(_)
                    | Executor::ProjectRelationships(_)
            ),
            InputKind::Prose => matches!(
                executor,
                Executor::Prose(_) | Executor::AsyncProse(_) | Executor::SuppressionFinalizer(_)
            ),
            InputKind::Html => matches!(
                executor,
                Executor::Prose(_)
                    | Executor::Headings(_)
                    | Executor::EmailAddresses(_)
                    | Executor::Html(_)
                    | Executor::SuppressionFinalizer(_)
            ),
            InputKind::Email => matches!(
                executor,
                Executor::Prose(_) | Executor::Email(_) | Executor::SuppressionFinalizer(_)
            ),
            InputKind::Pdf => matches!(executor, Executor::Pdf { .. }),
            InputKind::Svg => matches!(
                executor,
                Executor::Prose(_)
                    | Executor::AsyncProse(_)
                    | Executor::Svg(_)
                    | Executor::AsyncSvg(_)
                    | Executor::SuppressionFinalizer(_)
            ),
            InputKind::Image => matches!(
                executor,
                Executor::Prose(_)
                    | Executor::AsyncProse(_)
                    | Executor::ImagePixels(_)
                    | Executor::SuppressionFinalizer(_)
            ),
            InputKind::Structured => matches!(
                executor,
                Executor::Prose(_)
                    | Executor::AsyncProse(_)
                    | Executor::Record(_)
                    | Executor::Collection(_)
                    | Executor::SuppressionFinalizer(_)
            ),
            InputKind::Website => matches!(executor, Executor::Website(_)),
        }
    }

    /// Split a selection into rules this runner evaluates and per-rule rejections,
    /// so one unsupported check cannot discard the others' findings.
    pub(crate) fn partition(self, rules: &[Rule]) -> (Vec<Rule>, Vec<(Rule, ApplicabilityError)>) {
        let mut supported = Vec::new();
        let mut rejected = Vec::new();
        for rule in rules {
            match self.validate(std::slice::from_ref(rule), true) {
                Ok(()) => supported.push(rule.clone()),
                Err(error) => rejected.push((rule.clone(), error)),
            }
        }
        (supported, rejected)
    }

    /// Validate the complete selection before extraction or paid execution.
    /// `fields_selected` indicates explicit structured prose selectors.
    ///
    /// # Errors
    /// Rejects unsupported checks and missing field selection.
    pub fn validate(self, rules: &[Rule], fields_selected: bool) -> Result<(), ApplicabilityError> {
        for rule in rules {
            let executor_supported = self.supports_executor(rule.executor());
            let rule = rule.metadata();
            let reason = if !self.supports(rule) || !executor_supported {
                Some(match self.input {
                    InputKind::Html => "does not support HTML",
                    InputKind::Email => "does not support email",
                    InputKind::Pdf => {
                        "does not support PDF input; PDF input supports only PDF rules"
                    }
                    InputKind::Structured => "does not support structured input",
                    InputKind::Svg => match rule.analysis() {
                        Analysis::Html => "HTML rules require HTML input",
                        Analysis::Email => "email rules require email input",
                        _ => "does not support SVG",
                    },
                    InputKind::Image => "does not support images",
                    InputKind::Website => "does not support website capture inputs",
                    InputKind::Markdown | InputKind::Prose => {
                        if rule.requires_provider() && !self.asynchronous {
                            "remote prose rules require lint_async and an OpenRouter client"
                        } else {
                            match rule.analysis() {
                                Analysis::Headings => {
                                    "heading checks require complete heading facts"
                                }
                                Analysis::EmailAddresses => {
                                    "email address checks require Markdown or HTML"
                                }
                                Analysis::Prose => "remote prose rules require an async runner",
                                Analysis::MarkdownStructure => {
                                    "structure checks require Markdown structure and the appropriate runner"
                                }
                                Analysis::MarkdownMetadata => {
                                    "metadata checks require Markdown metadata"
                                }
                                Analysis::Structured => "structured rules require structured input",
                                Analysis::Html => "HTML rules require HTML input",
                                Analysis::Email => "email rules require email input",
                                Analysis::Pdf => "PDF rules require the PDF runner",
                                Analysis::Svg | Analysis::SvgPixels => {
                                    "SVG rules require the SVG runner"
                                }
                                Analysis::ImageAlt => {
                                    "image-alternative checks require captured image occurrences and page context"
                                }
                                Analysis::ImagePixels => "pixel checks require the image runner",
                                Analysis::LinkedSource => {
                                    "linked-source rules require the host source stage"
                                }
                                Analysis::SourceText => "source-text rules require a whole file",
                            }
                        }
                    }
                })
            } else if self.input == InputKind::Structured
                && rule.analysis() == Analysis::Prose
                && !fields_selected
            {
                Some("structured prose rules require explicit fields selectors")
            } else {
                None
            };
            if let Some(reason) = reason {
                return Err(ApplicabilityError {
                    rule: rule.id.clone(),
                    reason,
                });
            }
        }
        Ok(())
    }
}
