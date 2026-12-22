//! The CLI's explicitly assembled first-party suites.
use omnicaliber_core::rule_definition::Registry;

pub(crate) fn registry() -> Result<Registry, String> {
    static REGISTRY: std::sync::OnceLock<Result<Registry, String>> = std::sync::OnceLock::new();
    REGISTRY
        .get_or_init(|| {
            Registry::new(
                omnicaliber_core::rules::suite()
                    .into_iter()
                    .chain(rules_standard::suite())
                    .chain(rules_engineering::suite())
                    .chain(rules_contrib::suite())
                    .chain(rules_unslop::suite()),
            )
        })
        .clone()
}

#[cfg(test)]
mod composition_tests {
    #[test]
    fn host_exposes_its_complete_declared_catalog() -> Result<(), String> {
        let registry = super::registry()?;
        let expected: serde_json::Value =
            serde_json::from_str(include_str!("../../schemas/rules-native.json"))
                .map_err(|error| error.to_string())?;
        let expected: std::collections::BTreeSet<_> = expected
            .as_array()
            .ok_or("catalog must be an array")?
            .iter()
            .map(|entry| entry["id"].as_str().ok_or("catalog identity missing"))
            .collect::<Result<_, _>>()?;
        let actual: std::collections::BTreeSet<_> = registry
            .definitions()
            .map(|descriptor| descriptor.metadata().id())
            .collect();
        assert_eq!(actual, expected);
        Ok(())
    }
}
