//! Application-owned first-party suite composition.
pub(crate) fn registry() -> Result<omnicaliber_core::rule_definition::Registry, String> {
    omnicaliber_core::rule_definition::Registry::new(
        omnicaliber_core::rules::suite()
            .into_iter()
            .chain(rules_standard::suite())
            .chain(rules_engineering::suite())
            .chain(rules_contrib::suite())
            .chain(rules_unslop::suite()),
    )
}
