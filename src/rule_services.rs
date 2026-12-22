//! Host services that rules declare.
//!
//! A rule states each service it uses once, in its metadata. Hosts compare that
//! set with what they offer, and core passes a rule nothing outside it.
use serde::{Deserialize, Serialize};

/// The service name that a worker manifest declares to call the decision model.
pub(crate) const WORKER_DECISIONS: &str = "omnicaliber/decisions@1";

/// A service that a host supplies to a rule.
#[derive(
    Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize, schemars::JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum RuleService {
    /// A decision model, which can cost money and need a credential.
    DecisionModel,
    /// Answers grounded in web sources, from the verifier attached to the model.
    WebSearch,
    /// HTTP requests for URLs that the checked file names.
    UrlRetrieval,
    /// GitHub issue and pull request states.
    IssueStates,
    /// The project inventory that references resolve against. Files that a
    /// linked-source rule reads come with its input instead.
    ProjectFiles,
    /// Budgeted discovery and conflict localization for approved documents.
    DocumentReview,
}

impl RuleService {
    /// Every service, in the order that reports list them.
    pub const ALL: [Self; 6] = [
        Self::DecisionModel,
        Self::WebSearch,
        Self::UrlRetrieval,
        Self::IssueStates,
        Self::ProjectFiles,
        Self::DocumentReview,
    ];

    /// Name for messages, as in "needs a decision model".
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::DecisionModel => "a decision model",
            Self::WebSearch => "web search",
            Self::UrlRetrieval => "URL retrieval",
            Self::IssueStates => "GitHub issue states",
            Self::ProjectFiles => "project files",
            Self::DocumentReview => "approved document review",
        }
    }

    const fn bit(self) -> u8 {
        1 << self as u8
    }
}

/// A set of services: those that a rule needs, or those that a host offers.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct RuleServices(u8);

impl RuleServices {
    /// No services.
    pub const NONE: Self = Self(0);

    /// The set of `services`.
    #[must_use]
    pub const fn of(services: &[RuleService]) -> Self {
        let mut bits = 0;
        let mut index = 0;
        while index < services.len() {
            bits |= services[index].bit();
            index += 1;
        }
        Self(bits)
    }

    /// The services that a worker rule's manifest declares.
    ///
    /// # Errors
    /// Rejects a name that this host doesn't define.
    pub(crate) fn of_worker(declared: &[String]) -> Result<Self, String> {
        declared.iter().try_fold(Self::NONE, |set, name| {
            if name == WORKER_DECISIONS {
                Ok(set.with(RuleService::DecisionModel))
            } else {
                Err(format!("unknown service: {name}"))
            }
        })
    }

    /// This set and `service`.
    #[must_use]
    pub const fn with(self, service: RuleService) -> Self {
        Self(self.0 | service.bit())
    }

    /// Whether the set holds `service`.
    #[must_use]
    pub const fn contains(self, service: RuleService) -> bool {
        self.0 & service.bit() != 0
    }

    /// Whether the set holds no service.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// The services in this set that `offered` lacks. A host can run a rule when
    /// none are missing.
    #[must_use]
    pub const fn missing_from(self, offered: Self) -> Self {
        Self(self.0 & !offered.0)
    }

    /// The services in the set, in [`RuleService::ALL`] order.
    pub fn iter(self) -> impl Iterator<Item = RuleService> {
        RuleService::ALL
            .into_iter()
            .filter(move |service| self.contains(*service))
    }
}

/// Names the services in a sentence, such as "a decision model and web search".
impl std::fmt::Display for RuleServices {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let names: Vec<_> = self.iter().map(RuleService::name).collect();
        match names.as_slice() {
            [] => f.write_str("no service"),
            [only] => f.write_str(only),
            [first, second] => write!(f, "{first} and {second}"),
            [rest @ .., last] => write!(f, "{}, and {last}", rest.join(", ")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{RuleService, RuleServices};

    #[test]
    fn a_host_is_told_only_what_it_lacks() {
        let needs = RuleServices::of(&[RuleService::DecisionModel, RuleService::WebSearch]);
        let offered = RuleServices::of(&[RuleService::DecisionModel, RuleService::UrlRetrieval]);
        let missing = needs.missing_from(offered);
        assert_eq!(missing, RuleServices::of(&[RuleService::WebSearch]));
        assert!(needs.missing_from(needs).is_empty());
        assert!(
            RuleServices::NONE
                .missing_from(RuleServices::NONE)
                .is_empty()
        );
    }

    #[test]
    fn a_message_names_every_service() {
        let names = |services: &[RuleService]| RuleServices::of(services).to_string();
        assert_eq!(names(&[RuleService::UrlRetrieval]), "URL retrieval");
        assert_eq!(
            names(&[RuleService::WebSearch, RuleService::DecisionModel]),
            "a decision model and web search"
        );
        assert_eq!(
            names(&RuleService::ALL),
            "a decision model, web search, URL retrieval, GitHub issue states, project files, and approved document review"
        );
    }

    #[test]
    fn a_worker_service_maps_to_the_same_set() {
        let declared = |name: &str| RuleServices::of_worker(&[name.to_owned()]);
        assert_eq!(
            declared("omnicaliber/decisions@1"),
            Ok(RuleServices::of(&[RuleService::DecisionModel]))
        );
        assert!(declared("omnicaliber/search@1").is_err());
        assert_eq!(RuleServices::of_worker(&[]), Ok(RuleServices::NONE));
    }
}
