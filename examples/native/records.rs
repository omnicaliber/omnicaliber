//! Compare each offered price to an independently captured minimum.
use omnicaliber_core::execution::native::structured::{Field, StructuredCheck};

/// Evaluate independent records, retaining failures and proven price violations.
///
/// # Errors
/// A missing reference or offers input prevents the comparison.
pub(crate) fn compare(check: &mut StructuredCheck) -> Result<(), String> {
    let minimum = check.input("reference")?.fields()["minimum"].clone();
    let records = check.input("offers")?.records().to_vec();
    for record in records {
        let result = compare_price(&record.fields["price"], &minimum);
        match result {
            Ok(Some(evidence)) => {
                check.report_finding("offered price is below the minimum", &evidence);
            }
            Ok(None) => {}
            Err(error) => check.fail(format!("{}: {error}", record.pointer)),
        }
    }
    Ok(())
}

fn compare_price(
    price: &Field,
    minimum: &Field,
) -> Result<Option<[omnicaliber_core::execution::native::EvidenceRef; 2]>, String> {
    if price.value.decimal(false)? < minimum.value.decimal(false)? {
        Ok(Some([
            price.evidence().ok_or("missing price evidence")?,
            minimum.evidence().ok_or("missing minimum evidence")?,
        ]))
    } else {
        Ok(None)
    }
}
