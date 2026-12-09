//! Built-in uniqueness policies over selected records.
use super::record::AbsentPolicy;
use omnicaliber_core::{
    artifacts::structured::{Cell, Decimal, FieldSelector, Record},
    execution::ExecutionError,
    rules::{CheckResult, collection::CollectionCheck, record::finding},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
/// Select a business key independently of record identity.
#[derive(Clone, Debug, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Unique {
    /// `JSONPath` selecting at most one scalar within each record.
    pub key: String,
    /// Missing values make evaluation incomplete unless explicitly skipped.
    #[serde(default)]
    pub missing: AbsentPolicy,
    /// Nulls make evaluation incomplete unless explicitly skipped.
    #[serde(default)]
    pub null: AbsentPolicy,
}

/// Compiled uniqueness policy. Strings retain whitespace, case, and Unicode spelling.
#[derive(Clone, Debug)]
pub struct UniqueValues {
    policy: Unique,
    selector: FieldSelector,
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Key<'a> {
    Boolean(bool),
    Number(Decimal),
    String(&'a str),
}

impl UniqueValues {
    /// Compile the key selector once.
    ///
    /// # Errors
    /// Rejects invalid `JSONPath` syntax.
    pub fn new(policy: Unique) -> Result<Self, String> {
        Ok(Self {
            selector: FieldSelector::new(&policy.key).map_err(|error| error.to_string())?,
            policy,
        })
    }

    /// Effective options for introspection.
    #[must_use]
    pub fn policy(&self) -> &Unique {
        &self.policy
    }

    fn key<'a>(&self, cell: &'a Cell<'_>) -> Result<Option<Key<'a>>, String> {
        match cell.value() {
            serde_json::Value::Null => match self.policy.null {
                AbsentPolicy::Error => Err("null key".into()),
                AbsentPolicy::Skip => Ok(None),
            },
            serde_json::Value::Bool(value) => Ok(Some(Key::Boolean(*value))),
            serde_json::Value::Number(_) => cell
                .decimal(false)
                .map(|value| Some(Key::Number(value)))
                .map_err(|error| error.to_string()),
            serde_json::Value::String(value) => Ok(Some(Key::String(value))),
            _ => Err("expected a scalar key".into()),
        }
    }
}

impl CollectionCheck for UniqueValues {
    fn id(&self) -> &'static str {
        "omnicaliber/unique-values"
    }

    fn check(&self, records: &[Record<'_>]) -> CheckResult {
        let mut report = CheckResult::default();
        let cells: Vec<_> = records
            .iter()
            .map(|record| self.selector.select(record))
            .collect();
        let mut groups: BTreeMap<Key<'_>, Vec<&Cell<'_>>> = BTreeMap::new();
        for (record, cell) in records.iter().zip(&cells) {
            let result = match cell {
                Err(error) => Err(error.to_string()),
                Ok(None) => match self.policy.missing {
                    AbsentPolicy::Error => Err("missing key".into()),
                    AbsentPolicy::Skip => Ok(()),
                },
                Ok(Some(cell)) => self.key(cell).map(|key| {
                    if let Some(key) = key {
                        groups.entry(key).or_default().push(cell);
                    }
                }),
            };
            if let Err(error) = result {
                report.errors.push(ExecutionError::from(format!(
                    "{}: record {:?}, {}: {error}",
                    self.id(),
                    record.address(String::new(), false),
                    self.policy.key,
                )));
            }
        }
        for group in groups.values().filter(|group| group.len() > 1) {
            report.findings.push(finding(
                omnicaliber_core::rule_id::RuleId::from_static("omnicaliber/unique-values"),
                format!(
                    "{} has the same value in {} records",
                    self.policy.key,
                    group.len()
                ),
                group[0],
                &group[1..],
            ));
        }
        omnicaliber_core::execution::order_findings(&mut report.findings);
        report
    }
}
