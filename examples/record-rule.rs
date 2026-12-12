//! Run with `cargo run --example record-rule`.
use omnicaliber_core::rules::CheckResult;
use omnicaliber_core::{
    artifacts::structured::{FieldSelector, Input, Record, Selection},
    execution::lint_structured_with,
    rules::record::{RecordCheck, finding},
};

struct Market {
    name: &'static str,
    price: FieldSelector,
    cost: FieldSelector,
    fee: FieldSelector,
}
struct MarketPrices(Vec<Market>);
impl RecordCheck for MarketPrices {
    fn id(&self) -> &'static str {
        "example/market-prices"
    }
    fn check(&self, record: &Record<'_>) -> CheckResult {
        let mut report = CheckResult::default();
        // Markets are independent; price and fee comparisons within a market share inputs.
        for market in &self.0 {
            report.evaluate(self.id(), market.name, |report| {
                let price = market.price.select(record)?.ok_or("missing price")?;
                let cost = market.cost.select(record)?.ok_or("missing cost")?;
                let price_value = price.decimal(false)?;
                if price_value < cost.decimal(false)? {
                    report.findings.push(finding(
                        omnicaliber_core::rule_id::RuleId::new(self.id())?,
                        "price is below cost",
                        &price,
                        &[&cost],
                    ));
                }
                // A bad fee preserves the price finding, but cannot support a fee conclusion.
                let fee = market.fee.select(record)?.ok_or("missing fee")?;
                if fee.decimal(false)? > price_value {
                    report.findings.push(finding(
                        omnicaliber_core::rule_id::RuleId::new(self.id())?,
                        "fee exceeds price",
                        &fee,
                        &[&price],
                    ));
                }
                Ok(())
            });
        }
        report
    }
}

async fn check_prices(
    source: &str,
) -> Result<
    (
        Input<'_>,
        omnicaliber_core::execution::run_results::ArtifactReport,
    ),
    Box<dyn std::error::Error>,
> {
    let mut markets = Vec::new();
    for name in ["north", "south", "west"] {
        markets.push(Market {
            name,
            price: FieldSelector::new(&format!("$.{name}.price"))?,
            cost: FieldSelector::new(&format!("$.{name}.cost"))?,
            fee: FieldSelector::new(&format!("$.{name}.fee"))?,
        });
    }
    let rule = MarketPrices(markets);
    let input = Input::parse_jsonl(source);
    let report = lint_structured_with(
        &input,
        &Selection::default().compile()?,
        &[],
        &[&rule],
        None,
    )
    .await;
    if report.planned() {
        return Err("expected evaluation".into());
    }
    let report = report.into_artifacts().remove(0);
    Ok((input, report))
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let (_, report) = check_prices(
        r#"{
        "north":{"price":8,"cost":10,"fee":1},
        "south":{"price":12,"cost":10,"fee":"invalid"},
        "west":{"price":9,"cost":10,"fee":1}
    }"#
        .replace('\n', "")
        .as_str(),
    )
    .await?;
    for finding in report.findings() {
        println!(
            "{}: {} at {:?}",
            finding.rule_id,
            finding.message,
            finding.primary().structured
        );
    }
    for error in report.execution_errors() {
        eprintln!("{error}");
    }
    // This demonstration expects two findings and an incomplete evaluation.
    assert_eq!(report.findings().len(), 2);
    assert_eq!(report.execution_errors().len(), 1);
    Err(report.execution_errors()[0].clone().into())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "test fixtures")]
    use super::check_prices;

    #[tokio::test]
    async fn independent_markets_retain_findings_and_failures()
    -> Result<(), Box<dyn std::error::Error>> {
        for (price, fee, findings, errors) in [
            (12, "1", 0, 0),
            (8, "1", 3, 0),
            (12, "null", 0, 3),
            (8, "null", 3, 3),
        ] {
            let market = format!(r#"{{"price":{price},"cost":10,"fee":{fee}}}"#);
            let source = format!(r#"{{"north":{market},"south":{market},"west":{market}}}"#);
            let (input, report) = check_prices(&source).await?;
            assert_eq!(report.findings().len(), findings);
            assert_eq!(report.execution_errors().len(), errors);
            assert_eq!(
                report.snapshot(),
                &Some(omnicaliber_core::artifacts::text::TextSource::original_snapshot(&input)?)
            );
        }
        let missing = r#"{"north":{"cost":10,"fee":20},"south":{"price":12,"cost":10,"fee":1},"west":{"price":9,"cost":10,"fee":1}}"#;
        let (_, report) = check_prices(missing).await?;
        assert_eq!(report.findings().len(), 1);
        assert_eq!(report.execution_errors().len(), 1);
        assert!(report.execution_errors()[0].message.contains("north"));
        assert!(
            report.execution_errors()[0]
                .message
                .contains("missing price")
        );
        assert_eq!(
            report.findings()[0].fragments[0]
                .structured
                .as_ref()
                .unwrap()
                .field_pointer,
            "/west/price"
        );
        let source = r#"{"north":{"price":8,"cost":10,"fee":1},"south":{"price":12,"cost":10,"fee":"invalid"},"west":{"price":9,"cost":10,"fee":1}}"#;
        let (input, report) = check_prices(source).await?;
        assert_eq!(report.findings().len(), 2);
        assert_eq!(report.execution_errors().len(), 1);
        assert!(report.execution_errors()[0].message.contains("south"));
        assert_eq!(
            report.execution_errors()[0]
                .local
                .as_ref()
                .unwrap()
                .rule_ids,
            ["example/market-prices"]
        );
        assert_eq!(
            report.snapshot(),
            &Some(omnicaliber_core::artifacts::text::TextSource::original_snapshot(&input)?)
        );
        Ok(())
    }
}
