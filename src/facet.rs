//! The conceptual-type facet: data-only values that gate rule dispatch (ADR 0026).
//!
//! A conceptual type answers "what kind of thing is this" (a spec, a blog post,
//! a chart, a logo), orthogonal to the format [`Analysis`](crate::rules::catalog::Analysis)
//! axis that answers "what parser does this need". A ruleset targets artifacts by
//! conceptual type rather than by path or format, and the classifier emits one
//! value per facet namespace.
//!
//! This module is deliberately **data-only**: it is what dispatch reads, so it
//! must not reach the decision model, configuration, or I/O. Classification (the
//! decision-model judgment that *produces* these values) lives in the semantic
//! layer in [`crate::classify`]; the `pup.ron` boundary keeps the value types
//! here free of that machinery, the same discipline the claim and relationship
//! overlays follow.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;

/// The reserved value for "none of the targeted types fit": a first-class,
/// explicit outcome the classifier can pick, distinct from a low-confidence
/// `unknown`.
pub const OTHER: &str = "other";
/// The reserved value for "no confident classification": the uncertain middle
/// routed here rather than guessed, and never a target a rule can require.
pub const UNKNOWN: &str = "unknown";

/// A namespaced, versioned conceptual-type identifier, e.g. `genre/spec@1`,
/// `chart/chart@1`, or the wildcard `chart/*@1`.
///
/// `namespace` is the orthogonal facet (`genre`, `chart`, `audience`); within a
/// namespace an artifact carries a single value. `version` lets the vocabulary
/// evolve without silently reinterpreting old data. A `*` value is a requirement
/// wildcard ("any concrete value in this namespace"), never a classifier output.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ConceptualType {
    namespace: String,
    value: String,
    version: u32,
}

impl ConceptualType {
    /// Parse `namespace/value@version`. Namespace and value are lowercase
    /// `[a-z0-9-]+` (value may be the wildcard `*`); version is a positive
    /// integer.
    ///
    /// # Errors
    /// Rejects a malformed identifier, empty segments, an out-of-charset
    /// segment, or a zero/absent version.
    pub fn parse(text: &str) -> Result<Self, String> {
        let invalid = || format!("invalid conceptual type: {text:?}");
        let (left, version) = text.rsplit_once('@').ok_or_else(invalid)?;
        let (namespace, value) = left.split_once('/').ok_or_else(invalid)?;
        // Reject a leading-zero version so the identifier has one spelling, and so
        // the parser agrees with the stricter config-schema pattern.
        if version.len() > 1 && version.starts_with('0') {
            return Err(invalid());
        }
        let version: u32 = version.parse().map_err(|_| invalid())?;
        if version == 0 || !is_segment(namespace) || !(value == "*" || is_segment(value)) {
            return Err(invalid());
        }
        Ok(Self {
            namespace: namespace.to_owned(),
            value: value.to_owned(),
            version,
        })
    }

    /// Construct a concrete (non-wildcard) type the classifier emits.
    #[must_use]
    pub fn value(namespace: &str, value: &str, version: u32) -> Self {
        Self {
            namespace: namespace.to_owned(),
            value: value.to_owned(),
            version,
        }
    }

    /// The orthogonal facet this type belongs to.
    #[must_use]
    pub fn namespace(&self) -> &str {
        &self.namespace
    }

    /// The value within the namespace (possibly `*` for a requirement wildcard).
    #[must_use]
    pub fn value_name(&self) -> &str {
        &self.value
    }

    /// The vocabulary version.
    #[must_use]
    pub fn version(&self) -> u32 {
        self.version
    }

    /// Whether this is a requirement wildcard (`ns/*@v`).
    #[must_use]
    pub fn is_wildcard(&self) -> bool {
        self.value == "*"
    }

    /// Whether this value is a reserved outcome (`other`/`unknown`), which no
    /// rule may require and which never widens the classifier option set.
    #[must_use]
    pub fn is_reserved(&self) -> bool {
        self.value == OTHER || self.value == UNKNOWN
    }

    /// Whether a carried facet value `carried` satisfies this requirement.
    /// Same namespace and version, and either an exact value match or a wildcard
    /// against any concrete (non-reserved) value.
    #[must_use]
    pub fn satisfied_by(&self, carried: &ConceptualType) -> bool {
        self.namespace == carried.namespace
            && self.version == carried.version
            && if self.is_wildcard() {
                !carried.is_reserved()
            } else {
                self.value == carried.value
            }
    }
}

impl fmt::Display for ConceptualType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}@{}", self.namespace, self.value, self.version)
    }
}

impl Serialize for ConceptualType {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for ConceptualType {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::parse(&text).map_err(serde::de::Error::custom)
    }
}

fn is_segment(segment: &str) -> bool {
    !segment.is_empty()
        && segment
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

/// Which signal set a facet value, in cascade precedence order. A deterministic
/// signal (the owner's declared intent) outranks and overrides a model guess.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FacetSource {
    /// Front-matter `type:` declared by the author.
    Declared,
    /// A configured path glob.
    Path,
    /// A configured filename (e.g. `README`, `CHANGELOG`).
    Filename,
    /// The gated decision-model classifier.
    Model,
}

/// One classified facet value with its provenance and, for a model pick, the
/// calibrated score the routing decision gated on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Facet {
    /// The classified type (possibly a reserved `other`/`unknown` value).
    #[serde(rename = "type")]
    pub conceptual_type: ConceptualType,
    /// Which signal set it.
    pub source: FacetSource,
    /// The calibrated model score, present only for a model pick.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub score: Option<f64>,
}

/// The conceptual-type facets an artifact carries: at most one value per
/// namespace (single-label within a facet; multi-label across facets). This is
/// the data dispatch reads to decide which type-targeted rules run.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Facets {
    /// Classified value keyed by namespace.
    #[serde(flatten)]
    values: BTreeMap<String, Facet>,
}

impl Facets {
    /// An empty set, carrying no classified namespace.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Record the classified value for its namespace, replacing any prior value.
    pub fn insert(&mut self, facet: Facet) {
        self.values
            .insert(facet.conceptual_type.namespace().to_owned(), facet);
    }

    /// The value classified in `namespace`, if any.
    #[must_use]
    pub fn get(&self, namespace: &str) -> Option<&Facet> {
        self.values.get(namespace)
    }

    /// Whether the carried facets satisfy a rule's required type: the namespace
    /// is classified to a value that matches the requirement. A reserved
    /// `other`/`unknown` value never satisfies a requirement, so a rule gated on
    /// a type simply does not run when the artifact is not that type.
    #[must_use]
    pub fn satisfies(&self, required: &ConceptualType) -> bool {
        self.values
            .get(required.namespace())
            .is_some_and(|facet| required.satisfied_by(&facet.conceptual_type))
    }

    /// Iterate classified namespaces and their values, in namespace order.
    pub fn iter(&self) -> impl Iterator<Item = (&String, &Facet)> {
        self.values.iter()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "test fixtures")]
mod tests {
    use super::*;

    #[test]
    fn parses_and_renders_round_trip() {
        for text in ["genre/spec@1", "chart/chart@2", "audience/external@1"] {
            let parsed = ConceptualType::parse(text).unwrap();
            assert_eq!(parsed.to_string(), text);
        }
    }

    #[test]
    fn rejects_malformed_identifiers() {
        for text in [
            "genre/spec",     // no version
            "genre@1",        // no value
            "/spec@1",        // empty namespace
            "genre/@1",       // empty value
            "genre/spec@0",   // zero version
            "genre/spec@01",  // leading-zero version
            "Genre/Spec@1",   // uppercase
            "genre/spec@x",   // non-numeric version
            "genre/sp ace@1", // space
        ] {
            assert!(
                ConceptualType::parse(text).is_err(),
                "{text} should be rejected"
            );
        }
    }

    #[test]
    fn wildcard_matches_concrete_values_but_not_reserved() {
        let requirement = ConceptualType::parse("chart/*@1").unwrap();
        assert!(requirement.satisfied_by(&ConceptualType::value("chart", "chart", 1)));
        assert!(!requirement.satisfied_by(&ConceptualType::value("chart", OTHER, 1)));
        assert!(!requirement.satisfied_by(&ConceptualType::value("chart", UNKNOWN, 1)));
        // A different namespace or version never matches.
        assert!(!requirement.satisfied_by(&ConceptualType::value("genre", "chart", 1)));
        assert!(!requirement.satisfied_by(&ConceptualType::value("chart", "chart", 2)));
    }

    #[test]
    fn exact_requirement_matches_only_its_value() {
        let requirement = ConceptualType::parse("genre/email@1").unwrap();
        assert!(requirement.satisfied_by(&ConceptualType::value("genre", "email", 1)));
        assert!(!requirement.satisfied_by(&ConceptualType::value("genre", "spec", 1)));
    }

    #[test]
    fn facets_satisfy_only_a_matching_classified_namespace() {
        let mut facets = Facets::new();
        facets.insert(Facet {
            conceptual_type: ConceptualType::value("genre", "email", 1),
            source: FacetSource::Declared,
            score: None,
        });
        assert!(facets.satisfies(&ConceptualType::parse("genre/email@1").unwrap()));
        assert!(!facets.satisfies(&ConceptualType::parse("genre/spec@1").unwrap()));
        // Unclassified namespace: a chart rule does not run.
        assert!(!facets.satisfies(&ConceptualType::parse("chart/*@1").unwrap()));
    }

    #[test]
    fn reserved_outcome_never_satisfies() {
        let mut facets = Facets::new();
        facets.insert(Facet {
            conceptual_type: ConceptualType::value("chart", UNKNOWN, 1),
            source: FacetSource::Model,
            score: Some(0.3),
        });
        assert!(!facets.satisfies(&ConceptualType::parse("chart/*@1").unwrap()));
    }
}
