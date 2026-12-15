//! Canonical owner/name rule identities.
use std::{borrow::Cow, collections::BTreeSet, fmt};

use serde::{Deserialize, Serialize};

/// Validated identity independent of package, suite, and execution mechanism.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RuleId(Cow<'static, str>);

impl RuleId {
    /// Validate an owned canonical owner/name identity without leaking allocations.
    ///
    /// # Errors
    /// Rejects bare names, malformed components, and the retired built-in scope.
    pub fn new(value: impl AsRef<str>) -> Result<Self, String> {
        let value = value.as_ref();
        if !valid(value) {
            return Err(format!(
                "invalid rule identity {value:?}; use canonical owner/name (first-party rules use omnicaliber/name)"
            ));
        }
        Ok(Self(Cow::Owned(value.to_owned())))
    }

    /// Declare a source-code constant using the same validation as dynamic IDs.
    ///
    /// # Panics
    /// Panics for an invalid declaration; callers must use `new` for external input.
    #[must_use]
    pub const fn from_static(value: &'static str) -> Self {
        assert!(valid(value), "invalid static canonical rule identity");
        Self(Cow::Borrowed(value))
    }

    /// Validate an identity supplied by an external manifest or callback.
    ///
    /// # Errors
    /// Rejects malformed identities and the reserved first-party scope.
    pub fn external(value: impl AsRef<str>) -> Result<Self, String> {
        let id = Self::new(value)?;
        if id.as_str().starts_with("omnicaliber/") {
            return Err("the omnicaliber scope is reserved for host-composed rules".into());
        }
        Ok(id)
    }

    /// Canonical serialized spelling.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Every rule that a run's host and configuration define, enabled or not.
#[derive(Clone, Debug, Default)]
pub struct KnownRules {
    builtin: BTreeSet<RuleId>,
    plugins: Option<BTreeSet<String>>,
}

impl KnownRules {
    /// `plugins` is absent on a host that doesn't read plugin manifests.
    pub fn new(
        builtin: impl IntoIterator<Item = RuleId>,
        plugins: Option<BTreeSet<String>>,
    ) -> Self {
        Self {
            builtin: builtin.into_iter().collect(),
            plugins,
        }
    }

    /// Whether `name` is a first-party rule's name without its scope.
    #[must_use]
    pub fn first_party_name(&self, name: &str) -> bool {
        self.builtin
            .contains(format!("omnicaliber/{name}").as_str())
    }

    /// Whether a built-in rule or a configured plugin defines `id`.
    #[must_use]
    pub fn defines(&self, id: &str) -> bool {
        self.builtin.contains(id)
            || self
                .plugins
                .as_ref()
                .is_some_and(|plugins| plugins.contains(id))
    }

    /// Whether nothing defines `id`. Without plugin manifests, an ID outside the
    /// first-party scope might name a plugin's rule, so it isn't judged.
    #[must_use]
    pub fn undefined(&self, id: &str) -> bool {
        !self.builtin.contains(id)
            && match &self.plugins {
                Some(plugins) => !plugins.contains(id),
                None => id.starts_with("omnicaliber/"),
            }
    }
}

/// The qualified rule inside a check identity.
///
/// Native check identities are `<length>:<rule>` followed by `-` or `+<check>`,
/// where the length counts the rule's bytes. Any other identity is returned whole,
/// so callers that own plain `owner/name` identities can pass them unchanged.
#[must_use]
pub fn check_rule(check: &str) -> &str {
    if let Some((length, rest)) = check.split_once(':')
        && let Ok(length) = length.parse::<usize>()
        && let Some(rule) = rest.get(..length)
        && let Some(suffix) = rest.get(length..)
        && (suffix == "-" || suffix.starts_with('+'))
    {
        return rule;
    }
    check
}

const fn valid(value: &str) -> bool {
    let bytes = value.as_bytes();
    let mut slash = 0;
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        if byte == b'/' {
            if slash != 0 || index == 0 || index + 1 == bytes.len() {
                return false;
            }
            slash = index;
        } else if !(byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_' || byte == b'.') {
            return false;
        }
        index += 1;
    }
    if slash == 0 {
        return false;
    }
    if prefix(bytes, b"builtin/") {
        return false;
    }
    if prefix(bytes, b"omnicaliber/") {
        let mut previous_dash = true;
        index = slash + 1;
        while index < bytes.len() {
            let byte = bytes[index];
            if byte == b'-' {
                if previous_dash {
                    return false;
                }
                previous_dash = true;
            } else if byte.is_ascii_lowercase() || byte.is_ascii_digit() {
                previous_dash = false;
            } else {
                return false;
            }
            index += 1;
        }
        if previous_dash {
            return false;
        }
    }
    true
}

const fn prefix(value: &[u8], expected: &[u8]) -> bool {
    if value.len() < expected.len() {
        return false;
    }
    let mut index = 0;
    while index < expected.len() {
        if value[index] != expected[index] {
            return false;
        }
        index += 1;
    }
    true
}

impl std::ops::Deref for RuleId {
    type Target = str;
    fn deref(&self) -> &str {
        self.as_str()
    }
}

impl AsRef<str> for RuleId {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl std::borrow::Borrow<str> for RuleId {
    fn borrow(&self) -> &str {
        self.as_str()
    }
}

impl PartialEq<&str> for RuleId {
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == *other
    }
}

impl fmt::Display for RuleId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl TryFrom<String> for RuleId {
    type Error = String;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        if !valid(&value) {
            return Err(format!("invalid canonical rule identity: {value}"));
        }
        Ok(Self(Cow::Owned(value)))
    }
}

impl Serialize for RuleId {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for RuleId {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = String::deserialize(deserializer)?;
        Self::try_from(value).map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::RuleId;

    #[test]
    fn canonical_identity_round_trips() -> Result<(), Box<dyn std::error::Error>> {
        const ID: RuleId = RuleId::from_static("omnicaliber/preferred-terms");
        let id = RuleId::new("omnicaliber/preferred-terms")?;
        assert_eq!(
            serde_json::from_str::<RuleId>(&serde_json::to_string(&id)?)?,
            ID
        );
        assert_eq!(id, ID);
        Ok(())
    }

    #[test]
    fn check_identities_name_their_rule() {
        for (check, rule) in [
            ("22:omnicaliber/no-em-dash-", "omnicaliber/no-em-dash"),
            ("10:acme/check+sentences", "acme/check"),
            ("acme.lint/plugin_check", "acme.lint/plugin_check"),
            ("3:abc*", "3:abc*"),
        ] {
            assert_eq!(super::check_rule(check), rule);
        }
    }

    #[test]
    fn malformed_and_retired_identities_fail() {
        for value in [
            "no-em-dash",
            "builtin/no-em-dash",
            "/name",
            "owner/",
            "owner/a/b",
            "omnicaliber/Name",
            "omnicaliber/-name",
            "omnicaliber/a--b",
            "omnicaliber/a_b",
        ] {
            assert!(RuleId::new(value).is_err(), "{value}");
        }
    }

    #[test]
    fn external_registration_preserves_manifest_syntax_but_cannot_claim_host_ownership() {
        assert!(RuleId::external("omnicaliber/preferred-terms").is_err());
        assert!(RuleId::external("acme.lint/preferred_terms").is_ok());
    }
}
