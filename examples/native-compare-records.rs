//! Run a native price comparison using managed scalar and record inputs.
#[path = "native/records.rs"]
mod records;
mod support;
use omnicaliber_core::{
    execution::native::structured::Request,
    plugins::{Cancellation, Host},
};
use std::{collections::BTreeMap, path::Path};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), String> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let [policy, offers] = args.as_slice() else {
        return Err("usage: native-compare-records POLICY OFFERS".into());
    };
    let host = Host::load(&support::registry()?, Path::new(policy))?;
    let mut check = host
        .prepare_structured_check(
            "example/prices",
            Path::new(offers),
            &BTreeMap::from([
                (
                    "offers".into(),
                    Request {
                        source: "primary".into(),
                        records: Some("$.offers[*]".into()),
                        fields: BTreeMap::from([("price".into(), "$.price".into())]),
                    },
                ),
                (
                    "reference".into(),
                    Request {
                        source: "reference".into(),
                        records: None,
                        fields: BTreeMap::from([("minimum".into(), "$.minimum".into())]),
                    },
                ),
            ]),
            &Cancellation::default(),
        )
        .await?;
    let result = records::compare(&mut check);
    let report = check.finish(result);
    println!(
        "{}",
        serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?
    );
    std::process::exit(i32::from(report.exit_code()));
}
