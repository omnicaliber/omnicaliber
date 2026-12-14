//! Built-in ordered-field policies and prepared record evaluators.
use omnicaliber_core::execution::{ExecutionError, Finding};
use omnicaliber_core::{
    artifacts::structured::{Cell, FieldSelector, Record},
    rules::{CheckResult, record::finding},
};
use serde::{Deserialize, Serialize};
/// Explicit handling of an operand absent from the comparison domain.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum AbsentPolicy {
    /// Make evaluation incomplete.
    #[default]
    Error,
    /// Exclude this record after validating its other present operands.
    Skip,
}

/// Why a rule couldn't use the value a selector names in one record.
pub(super) enum Unusable {
    /// The selector matched nothing.
    Missing,
    /// The selected value is null.
    Null,
    /// The selector matched something other than one scalar. The text names the selector.
    Selection(String),
    /// The selected value has the wrong type or spelling.
    Value(String),
}
impl Unusable {
    pub(super) fn selection(error: impl std::fmt::Display) -> Self {
        Self::Selection(error.to_string())
    }
    pub(super) fn value(error: impl std::fmt::Display) -> Self {
        Self::Value(error.to_string())
    }
    /// Name `selector`, and suggest the usual fix for a root list. The message omits
    /// the rule ID, which reporters print, and the record, which the caller names.
    pub(super) fn error(self, record: &Record<'_>, selector: &str) -> ExecutionError {
        let problem = match self {
            Self::Missing => format!("{selector} is missing"),
            Self::Null => format!("{selector} is null"),
            Self::Selection(reason) => reason,
            Self::Value(reason) => format!("{selector}: {reason}"),
        };
        format!("{problem}{}", record.list_hint()).into()
    }
}

/// Operand selection and boundary policy; the comparison itself is Rust code.
#[derive(Clone, Debug, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Bounds {
    /// Selector for the lower bound or interval start.
    pub lower: String,
    /// Selector for the upper bound or interval end.
    pub upper: String,
    /// Accept equal values; defaults to true.
    #[serde(default = "allow_equal")]
    pub allow_equal: bool,
    /// Missing-field policy, independent of explicit nulls.
    #[serde(default)]
    pub missing: AbsentPolicy,
    /// Explicit-null policy.
    #[serde(default)]
    pub null: AbsentPolicy,
    /// Permit numeric strings, including CSV. Invalid for date intervals.
    #[serde(default)]
    pub numeric_strings: bool,
}
const fn allow_equal() -> bool {
    true
}

/// Compiled operand selectors shared by the omnicaliber/numeric-bound and omnicaliber/date-interval rules.
#[derive(Clone, Debug)]
pub struct OrderedFields {
    bounds: Bounds,
    lower: FieldSelector,
    upper: FieldSelector,
}
impl OrderedFields {
    /// Compile both selectors, including when a containing rule is disabled.
    ///
    /// # Errors
    /// Rejects invalid selectors.
    pub fn new(bounds: Bounds) -> Result<Self, String> {
        Ok(Self {
            lower: FieldSelector::new(&bounds.lower).map_err(|e| e.to_string())?,
            upper: FieldSelector::new(&bounds.upper).map_err(|e| e.to_string())?,
            bounds,
        })
    }
    /// Original configuration for effective-rule descriptions.
    #[must_use]
    pub fn bounds(&self) -> &Bounds {
        &self.bounds
    }

    fn check<'a, T: Ord>(
        &self,
        record: &'a Record<'_>,
        id: &'static str,
        convert: impl Fn(&Cell<'a>) -> Result<T, omnicaliber_core::artifacts::structured::ScalarError>,
    ) -> CheckResult {
        let mut report = CheckResult::default();
        match self.compare(record, id, convert) {
            Ok(finding) => report.findings.extend(finding),
            Err(error) => report.errors.push(error),
        }
        report
    }

    fn compare<'a, T: Ord>(
        &self,
        record: &'a Record<'_>,
        id: &'static str,
        convert: impl Fn(&Cell<'a>) -> Result<T, omnicaliber_core::artifacts::structured::ScalarError>,
    ) -> Result<Option<Finding>, ExecutionError> {
        let Bounds { lower, upper, .. } = &self.bounds;
        let select = |fields: &FieldSelector, selector: &str| {
            fields
                .select(record)
                .map_err(|error| Unusable::selection(error).error(record, selector))
        };
        let lower_cell = select(&self.lower, lower)?;
        let upper_cell = select(&self.upper, upper)?;
        let low = self
            .convert_present(lower_cell.as_ref(), &convert)
            .map_err(|reason| reason.error(record, lower))?;
        let high = self
            .convert_present(upper_cell.as_ref(), &convert)
            .map_err(|reason| reason.error(record, upper))?;
        if let (Some(low), Some(high), Some(lower_cell), Some(upper_cell)) =
            (low, high, lower_cell, upper_cell)
            && (low > high || (!self.bounds.allow_equal && low == high))
        {
            let relation = if self.bounds.allow_equal {
                "less than or equal to"
            } else {
                "less than"
            };
            return Ok(Some(finding(
                omnicaliber_core::rule_id::RuleId::from_static(id),
                format!("{lower} must be {relation} {upper}"),
                &lower_cell,
                &[&upper_cell],
            )));
        }
        Ok(None)
    }
    fn convert_present<'a, T>(
        &self,
        cell: Option<&Cell<'a>>,
        convert: impl Fn(&Cell<'a>) -> Result<T, omnicaliber_core::artifacts::structured::ScalarError>,
    ) -> Result<Option<T>, Unusable> {
        match cell {
            None => match self.bounds.missing {
                AbsentPolicy::Error => Err(Unusable::Missing),
                AbsentPolicy::Skip => Ok(None),
            },
            Some(cell) if cell.value().is_null() => match self.bounds.null {
                AbsentPolicy::Error => Err(Unusable::Null),
                AbsentPolicy::Skip => Ok(None),
            },
            Some(cell) => convert(cell).map(Some).map_err(Unusable::value),
        }
    }
    pub(crate) fn numeric(&self, record: &Record<'_>) -> CheckResult {
        self.check(record, "omnicaliber/numeric-bound", |cell| {
            cell.decimal(self.bounds.numeric_strings)
        })
    }
    pub(crate) fn dates(&self, record: &Record<'_>) -> CheckResult {
        self.check(record, "omnicaliber/date-interval", Cell::date)
    }
}
