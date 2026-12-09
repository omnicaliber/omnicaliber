//! Built-in ordered-field policies and prepared record evaluators.
use omnicaliber_core::execution::Finding;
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
    ) -> Result<Vec<Finding>, Box<dyn std::error::Error + Send + Sync>> {
        let lower = self.lower.select(record)?;
        let upper = self.upper.select(record)?;
        let low = self
            .convert_present(lower.as_ref(), &convert)
            .map_err(|error| format!("{}: {error}", self.bounds.lower))?;
        let high = self
            .convert_present(upper.as_ref(), &convert)
            .map_err(|error| format!("{}: {error}", self.bounds.upper))?;
        if let (Some(low), Some(high), Some(lower), Some(upper)) = (low, high, lower, upper)
            && (low > high || (!self.bounds.allow_equal && low == high))
        {
            return Ok(vec![finding(
                omnicaliber_core::rule_id::RuleId::new(id)?,
                format!(
                    "{} must be {} {}",
                    self.bounds.lower,
                    if self.bounds.allow_equal {
                        "less than or equal to"
                    } else {
                        "less than"
                    },
                    self.bounds.upper
                ),
                &lower,
                &[&upper],
            )]);
        }
        Ok(Vec::new())
    }
    fn convert_present<'a, T>(
        &self,
        cell: Option<&Cell<'a>>,
        convert: impl Fn(&Cell<'a>) -> Result<T, omnicaliber_core::artifacts::structured::ScalarError>,
    ) -> Result<Option<T>, Box<dyn std::error::Error + Send + Sync>> {
        match cell {
            None => match self.bounds.missing {
                AbsentPolicy::Error => Err("missing operand".into()),
                AbsentPolicy::Skip => Ok(None),
            },
            Some(cell) if cell.value().is_null() => match self.bounds.null {
                AbsentPolicy::Error => Err("null operand".into()),
                AbsentPolicy::Skip => Ok(None),
            },
            Some(cell) => Ok(Some(convert(cell)?)),
        }
    }
    pub(crate) fn numeric(&self, record: &Record<'_>) -> CheckResult {
        let mut report = CheckResult::default();
        report.evaluate(
            "omnicaliber/numeric-bound",
            record.address(String::new(), false),
            |report| {
                report.findings.extend(self.check(
                    record,
                    "omnicaliber/numeric-bound",
                    |cell| cell.decimal(self.bounds.numeric_strings),
                )?);
                Ok(())
            },
        );
        report
    }
    pub(crate) fn dates(&self, record: &Record<'_>) -> CheckResult {
        let mut report = CheckResult::default();
        report.evaluate(
            "omnicaliber/date-interval",
            record.address(String::new(), false),
            |report| {
                report.findings.extend(self.check(
                    record,
                    "omnicaliber/date-interval",
                    Cell::date,
                )?);
                Ok(())
            },
        );
        report
    }
}
