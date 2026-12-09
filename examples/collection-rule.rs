//! Run with `cargo run --example collection-rule`.
use omnicaliber_core::rules::CheckResult;
use omnicaliber_core::{
    artifacts::structured::{Cell, FieldSelector, Input, Record, Selection},
    execution::lint_structured_with_collection,
    rules::{collection::CollectionCheck, record::finding},
};

struct AtMostOnePrimary {
    primary: FieldSelector,
}
impl AtMostOnePrimary {
    fn selected<'a>(&self, record: &'a Record<'_>) -> Result<Option<Cell<'a>>, String> {
        let cell = self
            .primary
            .select(record)
            .map_err(|error| error.to_string())?
            .ok_or("missing primary flag")?;
        match cell.value().as_bool() {
            Some(true) => Ok(Some(cell)),
            Some(false) => Ok(None),
            None => Err("primary must be a boolean".into()),
        }
    }
}
impl CollectionCheck for AtMostOnePrimary {
    fn id(&self) -> &'static str {
        "example/at-most-one-primary"
    }
    fn check(&self, records: &[Record<'_>]) -> CheckResult {
        let mut report = CheckResult::default();
        let mut primary = Vec::new();
        for record in records {
            report.evaluate(self.id(), record.address(String::new(), false), |_report| {
                if let Some(cell) = self.selected(record)? {
                    primary.push(cell);
                }
                Ok(())
            });
        }
        // Multiple known primary contacts violate the rule even if another flag is invalid.
        if primary.len() > 1 {
            report.findings.push(finding(
                omnicaliber_core::rule_id::RuleId::from_static("example/at-most-one-primary"),
                "at most one contact may be primary",
                &primary[0],
                &primary.iter().skip(1).collect::<Vec<_>>(),
            ));
        }
        report
    }
}

async fn check_contacts(
    source: &str,
) -> Result<omnicaliber_core::execution::run_results::ArtifactReport, Box<dyn std::error::Error>> {
    let rule = AtMostOnePrimary {
        primary: FieldSelector::new("$.primary")?,
    };
    let input = Input::parse_jsonl(source);
    let selection = Selection {
        record_id: Some("$.id".into()),
        ..Selection::default()
    }
    .compile()?;
    let report =
        lint_structured_with_collection(&input, &selection, &[], &[], &[&rule], None).await;
    if report.planned() {
        return Err("expected evaluation".into());
    }
    let report = report.into_artifacts().remove(0);
    Ok(report)
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let report = check_contacts(
        "{\"id\":\"alice\",\"primary\":true}\n{\"id\":\"bob\",\"primary\":\"invalid\"}\n{\"id\":\"carol\",\"primary\":true}",
    )
    .await?;
    for finding in report.findings() {
        println!("{}: {}", finding.rule_id, finding.message);
        println!("  primary: {:?}", finding.fragments[0].structured);
        println!("  related: {:?}", finding.related);
    }
    if let Some(error) = report.execution_errors().first() {
        return Err(error.clone().into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::check_contacts;

    #[tokio::test]
    async fn native_rule_reports_conflicts_and_retains_incomplete_status()
    -> Result<(), Box<dyn std::error::Error>> {
        let one = "{\"id\":\"alice\",\"primary\":true}\n{\"id\":\"bob\",\"primary\":false}";
        let report = check_contacts(one).await?;
        assert!(report.findings().is_empty() && report.execution_errors().is_empty());
        let unknown = "{\"id\":\"bob\",\"primary\":\"invalid\"}";
        let report = check_contacts(unknown).await?;
        assert!(report.findings().is_empty());
        assert_eq!(report.execution_errors().len(), 1);
        assert!(report.execution_errors()[0].message.contains("bob"));
        let conflicts = format!("{one}\n{{\"id\":\"carol\",\"primary\":true}}");
        let report = check_contacts(&conflicts).await?;
        assert_eq!(report.findings().len(), 1);
        assert_eq!(report.findings()[0].related.len(), 1);
        assert!(report.execution_errors().is_empty());
        let incomplete = format!("{conflicts}\n{{\"id\":\"dave\",\"primary\":\"yes\"}}");
        let report = check_contacts(&incomplete).await?;
        assert_eq!(report.findings().len(), 1);
        assert_eq!(report.execution_errors().len(), 1);
        assert_eq!(
            report.execution_errors()[0]
                .local
                .as_ref()
                .map(|local| &local.rule_ids),
            Some(&vec!["example/at-most-one-primary".to_owned()])
        );
        Ok(())
    }
}
