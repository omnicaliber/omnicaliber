//! Allowlist and denylist policy over the email addresses in a document.
use omnicaliber_core::{
    artifacts::{
        email_addresses::{Context, EmailAddress, EmailAddressFacts},
        text::TextSource,
    },
    execution::Finding,
    finding_management::suppressions::Suppressions,
    rule_id::RuleId,
};

use crate::email_address_policy::Options;

const ID: &str = "omnicaliber/email-address-policy";

/// One configured pattern, in lowercase.
#[derive(Debug, PartialEq, Eq)]
enum Entry {
    Address(String),
    Domain(String),
    Subdomains(String),
}

impl Entry {
    fn parse(list: &str, text: &str) -> Result<Self, String> {
        let invalid = |reason: &str| {
            format!(
                "{list} entry {text:?} {reason}; use a domain (acme.com), its subdomains \
                 (*.acme.com), or one address (help@acme.com)"
            )
        };
        let lower = text.to_lowercase();
        let (entry, domain) = if let Some((local, domain)) = lower.rsplit_once('@') {
            if local.is_empty() || local.contains(|ch: char| ch.is_whitespace() || ch == '*') {
                return Err(invalid("has no valid name before the `@`"));
            }
            (Self::Address(lower.clone()), domain)
        } else if let Some(domain) = lower.strip_prefix("*.") {
            (Self::Subdomains(domain.to_owned()), domain)
        } else {
            (Self::Domain(lower.clone()), lower.as_str())
        };
        let label = |label: &str| {
            !label.is_empty()
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label.chars().all(|ch| ch.is_alphanumeric() || ch == '-')
        };
        if !domain.contains('.') || !domain.split('.').all(label) {
            return Err(invalid("has no valid domain"));
        }
        Ok(entry)
    }

    /// Whether this entry matches everything that `other` does.
    fn covers(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Address(own), Self::Address(other))
            | (Self::Domain(own), Self::Domain(other)) => own == other,
            (Self::Domain(own), Self::Address(other)) => other
                .rsplit_once('@')
                .is_some_and(|(_, domain)| domain == own),
            (Self::Subdomains(own), Self::Address(other)) => other
                .rsplit_once('@')
                .is_some_and(|(_, domain)| below(domain, own)),
            (Self::Subdomains(own), Self::Domain(other)) => below(other, own),
            (Self::Subdomains(own), Self::Subdomains(other)) => own == other || below(other, own),
            (Self::Address(_), _) | (Self::Domain(_), Self::Subdomains(_)) => false,
        }
    }

    fn spelling(&self) -> String {
        match self {
            Self::Address(text) | Self::Domain(text) => text.clone(),
            Self::Subdomains(domain) => format!("*.{domain}"),
        }
    }
}

fn below(domain: &str, parent: &str) -> bool {
    domain
        .strip_suffix(parent)
        .is_some_and(|prefix| prefix.ends_with('.'))
}

/// Validated lists.
pub(crate) struct Policy {
    allowlist: Option<Vec<Entry>>,
    denylist: Vec<Entry>,
    include_code: bool,
}

impl Policy {
    pub(crate) fn new(options: &Options) -> Result<Self, String> {
        let parse = |name: &str, list: &Option<Vec<String>>| {
            let Some(list) = list else { return Ok(None) };
            if list.is_empty() {
                return Err(format!("{name} is empty; add an entry or remove the list"));
            }
            list.iter()
                .map(|text| Entry::parse(name, text))
                .collect::<Result<Vec<_>, _>>()
                .map(Some)
        };
        let allowlist = parse("allowlist", &options.allowlist)?;
        let denylist = parse("denylist", &options.denylist)?;
        if allowlist.is_none() && denylist.is_none() {
            return Err("set an allowlist, a denylist, or both".into());
        }
        let denylist = denylist.unwrap_or_default();
        for allowed in allowlist.iter().flatten() {
            if let Some(denied) = denylist.iter().find(|denied| denied.covers(allowed)) {
                return Err(format!(
                    "allowlist entry {:?} has no effect, because the denylist entry {:?} covers it \
                     and the denylist wins",
                    allowed.spelling(),
                    denied.spelling()
                ));
            }
        }
        Ok(Self {
            allowlist,
            denylist,
            include_code: options.include_code,
        })
    }

    /// Why the policy rejects an address.
    fn violation(&self, address: &EmailAddress) -> Option<String> {
        let text = &address.address;
        if !address.valid {
            return self.allowlist.is_some().then(|| {
                format!("{text:?} isn't a valid email address, so it can't match the allowlist.")
            });
        }
        let found = Entry::Address(text.to_lowercase());
        if let Some(denied) = self.denylist.iter().find(|entry| entry.covers(&found)) {
            return Some(format!(
                "{text:?} matches the denylist entry {:?}.",
                denied.spelling()
            ));
        }
        self.allowlist
            .as_ref()
            .is_some_and(|allowed| !allowed.iter().any(|entry| entry.covers(&found)))
            .then(|| format!("{text:?} doesn't match any allowlist entry."))
    }

    pub(crate) fn check(
        &self,
        facts: &EmailAddressFacts,
        source: &dyn TextSource,
        suppressions: &Suppressions,
    ) -> Vec<Finding> {
        facts
            .addresses()
            .iter()
            .filter(|address| self.include_code || address.context == Context::Prose)
            .filter_map(|address| {
                let message = self.violation(address)?;
                (!suppressions.suppressed(source, ID, address.span.start)).then(|| Finding {
                    rule_id: RuleId::from_static(ID),
                    finding_code: None,
                    reference_type: None,
                    structured: None,
                    message,
                    span: address.span.clone(),
                    related: Vec::new(),
                    frequency: None,
                    confidence: None,
                    fix: None,
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn error(allowlist: Option<&[&str]>, denylist: Option<&[&str]>) -> Option<String> {
        let owned =
            |list: &[&str]| -> Vec<String> { list.iter().map(ToString::to_string).collect() };
        Policy::new(&Options {
            allowlist: allowlist.map(owned),
            denylist: denylist.map(owned),
            include_code: false,
        })
        .err()
    }

    #[test]
    fn invalid_entries_and_missing_lists_are_rejected() {
        assert!(error(None, None).is_some());
        assert!(error(Some(&[]), None).is_some());
        for entry in [
            "acme",
            "",
            "*",
            "*.com",
            "*acme.com",
            "@acme.com",
            "*@acme.com",
            "a@*.acme.com",
            "acme..com",
            "acme.com ",
            "https://acme.com",
            "a b@acme.com",
        ] {
            let expected = format!("denylist entry {entry:?}");
            assert!(
                error(None, Some(&[entry])).is_some_and(|error| error.starts_with(&expected)),
                "{entry:?}"
            );
        }
    }

    #[test]
    fn an_allowlist_entry_that_the_denylist_covers_is_rejected() {
        for (allowed, denied, rejected) in [
            ("help@acme.com", "acme.com", true),
            ("help@mail.acme.com", "*.acme.com", true),
            ("ACME.com", "acme.com", true),
            ("mail.acme.com", "*.acme.com", true),
            ("*.mail.acme.com", "*.acme.com", true),
            ("acme.com", "old@acme.com", false),
            ("acme.com", "*.acme.com", false),
            ("*.acme.com", "acme.com", false),
            ("*.acme.com", "mail.acme.com", false),
            ("notacme.com", "*.acme.com", false),
        ] {
            assert_eq!(
                error(Some(&[allowed]), Some(&[denied])).is_some(),
                rejected,
                "allow {allowed}, deny {denied}"
            );
        }
    }
}
