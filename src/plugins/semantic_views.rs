//! Resolve semantic views before starting workers (ADR 0083).
use super::manifests::Plugins;
use crate::config::{
    CompiledSet, Config,
    plugins::{self, FileSet, Rule, SetInput, ViewBinding, ViewContract},
};
use std::path::Path;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::Arc;

#[derive(Clone)]
pub(super) struct ResolvedView {
    pub binding: ViewBinding,
    #[cfg(not(target_arch = "wasm32"))]
    pub key: String,
    #[cfg(not(target_arch = "wasm32"))]
    pub validator: Arc<jsonschema::Validator>,
}

fn validator(contract: &ViewContract) -> Result<jsonschema::Validator, String> {
    let invalid = || format!("expected namespace/name@major, got {}", contract.capability);
    let (name, version) = contract.capability.split_once('@').ok_or_else(invalid)?;
    let (namespace, name) = name.split_once('/').ok_or_else(invalid)?;
    plugins::identity(namespace)?;
    plugins::identity(name)?;
    if version.starts_with('0')
        || !version.bytes().all(|b| b.is_ascii_digit())
        || version.is_empty()
    {
        return Err(invalid());
    }
    jsonschema::validator_for(&contract.schema)
        .map_err(|e| format!("invalid occurrence schema: {e}"))
}

pub(super) fn validate_export(name: &str, rule: &Rule) -> Result<(), String> {
    if let Some(contract) = &rule.provides {
        if rule.sets.is_empty() || rule.sets.values().any(|s| s.view.is_some()) {
            return Err(format!(
                "{name}: providers require document inputs for each set"
            ));
        }
        validator(contract)?;
    }
    for contract in rule.sets.values().filter_map(|s| s.view.as_ref()) {
        validator(contract)?;
    }
    Ok(())
}

impl Plugins {
    pub(super) fn bind_views(&mut self, config: &Config, root: &Path) -> Result<(), String> {
        for (name, binding) in &config.semantic_views {
            plugins::identity(name)?;
            let rule = self.rule(&binding.provider)?;
            let contract = rule
                .provides
                .as_ref()
                .ok_or_else(|| format!("{} is not a semantic provider", binding.provider))?;
            let schema = validator(contract)?;
            #[cfg(target_arch = "wasm32")]
            drop(schema);
            if binding.inventory.view.is_some() || !binding.options.is_object() {
                return Err(format!(
                    "{name}: expected a file inventory and options object"
                ));
            }
            CompiledSet::new(&binding.inventory, root)?;
            plugins::schema(&rule.options_schema, &binding.options, name)?;
            let view = ResolvedView {
                #[cfg(not(target_arch = "wasm32"))]
                key: crate::execution::identity::digest(
                    "semantic-view-v1",
                    &serde_json::json!(binding),
                ),
                binding: binding.clone(),
                #[cfg(not(target_arch = "wasm32"))]
                validator: Arc::new(schema),
            };
            self.views.insert(name.clone(), view);
        }
        Ok(())
    }

    pub(crate) fn inventory<'a>(&'a self, set: &'a FileSet) -> Result<&'a FileSet, String> {
        match &set.view {
            None => Ok(set),
            Some(name) => self
                .views
                .get(name)
                .map(|v| &v.binding.inventory)
                .ok_or_else(|| format!("unknown semantic view {name}")),
        }
    }

    pub(super) fn validate_binding(
        &self,
        id: &str,
        role: &str,
        input: &SetInput,
        set: &FileSet,
    ) -> Result<(), String> {
        match (&input.view, &set.view) {
            (None, None) => Ok(()),
            (Some(contract), Some(name)) => {
                let view = self
                    .views
                    .get(name)
                    .ok_or_else(|| format!("{id}: unknown semantic view {name}"))?;
                let provider = self.rule(&view.binding.provider)?;
                if !set.files.is_empty()
                    || !set.optional_files.is_empty()
                    || !set.exclude.is_empty()
                {
                    return Err(format!(
                        "{id}: sets.{role}: view already supplies the inventory"
                    ));
                }
                if provider.provides.as_ref() != Some(contract) || !provider.sets.contains_key(role)
                {
                    return Err(format!(
                        "{id}: incompatible provider for {} in sets.{role}",
                        contract.capability
                    ));
                }
                Ok(())
            }
            _ => Err(format!("{id}: sets.{role}: view must match the manifest")),
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl super::Host {
    pub(super) fn bound_views(&self, id: &str) -> impl Iterator<Item = (&str, &ResolvedView)> {
        self.settings()
            .rules
            .get(id)
            .and_then(|r| r.sets.as_ref())
            .into_iter()
            .flat_map(|sets| &sets.0)
            .filter_map(|(role, set)| {
                Some((role.as_str(), self.plugins.views.get(set.view.as_ref()?)?))
            })
    }

    pub(super) fn bound_view(&self, id: &str, role: &str) -> Option<&ResolvedView> {
        self.bound_views(id)
            .find(|(name, _)| *name == role)
            .map(|(_, view)| view)
    }

    pub(crate) fn view_info(&self, id: &str, role: &str) -> Option<serde_json::Value> {
        let view = self.bound_view(id, role)?;
        let provider = &view.binding.provider;
        let worker = self.plugins.rule_worker(provider).ok()?;
        let contract = self.rule_definition(provider).ok()?.provides.as_ref()?;
        Some(serde_json::json!({
            "provider": provider, "version":worker.manifest.version, "capability":contract.capability,
            "binding":view.key,
        }))
    }

    pub(crate) fn view_key(&self, id: &str, role: &str) -> Option<&str> {
        self.bound_view(id, role).map(|v| v.key.as_str())
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl ResolvedView {
    pub(super) fn validate_fact(
        &self,
        fact: &mut super::protocol::Fact,
        snapshot: &super::protocol::Snapshot,
    ) -> Result<(), String> {
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Occurrence {
            snapshot: super::protocol::Snapshot,
            occurrence: serde_json::Value,
        }
        let value: Occurrence =
            serde_json::from_value(fact.value.take()).map_err(|e| e.to_string())?;
        if &value.snapshot != snapshot {
            return Err("stale occurrence snapshot".into());
        }
        if fact.location.is_none() {
            return Err("semantic occurrence requires a location".into());
        }
        self.validator
            .validate(&value.occurrence)
            .map_err(|e| format!("invalid occurrence: {e}"))?;
        fact.value = value.occurrence;
        Ok(())
    }
}
