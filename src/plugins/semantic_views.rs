//! Resolve semantic views before starting workers (ADR 0083).
use super::manifests::Plugins;
use crate::config::{
    CompiledSet, Config,
    plugins::{self, FileSet, Manifest, SetInput},
};
use std::path::Path;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::Arc;

#[derive(Clone, serde::Serialize)]
pub(crate) struct RoleBinding {
    pub provider: String,
    pub inventory: FileSet,
    pub options: serde_json::Value,
}

#[derive(Clone)]
pub(crate) struct ResolvedView {
    pub binding: RoleBinding,
    #[cfg(not(target_arch = "wasm32"))]
    pub key: String,
    #[cfg(not(target_arch = "wasm32"))]
    pub validator: Arc<jsonschema::Validator>,
}

fn validator(
    capability: &str,
    schema: &serde_json::Value,
) -> Result<jsonschema::Validator, String> {
    let invalid = || format!("expected namespace/name@major, got {capability}");
    let (name, version) = capability.split_once('@').ok_or_else(invalid)?;
    let (namespace, name) = name.split_once('/').ok_or_else(invalid)?;
    plugins::identity(namespace)?;
    plugins::identity(name)?;
    if version.starts_with('0')
        || !version.bytes().all(|b| b.is_ascii_digit())
        || version.is_empty()
    {
        return Err(invalid());
    }
    jsonschema::validator_for(schema).map_err(|e| format!("invalid occurrence schema: {e}"))
}

pub(super) fn validate_contracts(manifest: &Manifest) -> Result<(), String> {
    for (capability, schema) in &manifest.view_schemas {
        validator(capability, schema)?;
    }
    for (name, rule) in &manifest.rules {
        if rule.provides.is_some()
            && (rule.sets.is_empty() || rule.sets.values().any(|s| s.view.is_some()))
        {
            return Err(format!(
                "{name}: providers require document inputs for each set"
            ));
        }
        for capability in rule
            .provides
            .iter()
            .chain(rule.sets.values().filter_map(|s| s.view.as_ref()))
        {
            if !manifest.view_schemas.contains_key(capability) {
                return Err(format!(
                    "{name}: missing view_schemas declaration for {capability}"
                ));
            }
        }
    }
    Ok(())
}

impl Plugins {
    pub(super) fn bind_views(&mut self, config: &Config, root: &Path) -> Result<(), String> {
        for (name, binding) in &config.semantic_views {
            plugins::identity(name)?;
            let provider = &binding.provider;
            let rule = self.rule(provider)?;
            let Some(capability) = rule.provides.as_ref() else {
                return Err(format!("{provider} is not a semantic provider"));
            };
            let occurrence = &self.rule_worker(provider)?.manifest.view_schemas[capability];
            let schema = validator(capability, occurrence)?;
            #[cfg(target_arch = "wasm32")]
            drop(schema);
            if binding.roles.is_empty() || !binding.options.is_object() {
                return Err(format!(
                    "{name}: expected nonempty roles and an options object"
                ));
            }
            plugins::schema(&rule.options_schema, &binding.options, name)?;
            #[cfg(not(target_arch = "wasm32"))]
            let schema = Arc::new(schema);
            let mut roles = std::collections::BTreeMap::new();
            for (role, inventory) in &binding.roles {
                if !rule.sets.contains_key(role) || inventory.view.is_some() {
                    return Err(format!(
                        "{name}: expected a file inventory for a declared provider role, got {role}"
                    ));
                }
                CompiledSet::new(inventory, root)
                    .map_err(|error| format!("{name}.roles.{role}: {error}"))?;
                let request = RoleBinding {
                    provider: provider.clone(),
                    inventory: inventory.clone(),
                    options: binding.options.clone(),
                };
                roles.insert(
                    role.clone(),
                    ResolvedView {
                        #[cfg(not(target_arch = "wasm32"))]
                        key: crate::execution::identity::digest(
                            "semantic-view-v1",
                            &serde_json::json!(request),
                        ),
                        binding: request,
                        #[cfg(not(target_arch = "wasm32"))]
                        validator: schema.clone(),
                    },
                );
            }
            self.views.insert(name.clone(), roles);
        }
        Ok(())
    }

    pub(crate) fn view(&self, name: &str, role: &str) -> Result<&ResolvedView, String> {
        self.views
            .get(name)
            .ok_or_else(|| format!("unknown semantic view {name}"))?
            .get(role)
            .ok_or_else(|| format!("semantic view {name} has no role {role}"))
    }

    pub(crate) fn inventory<'a>(
        &'a self,
        role: &str,
        set: &'a FileSet,
    ) -> Result<&'a FileSet, String> {
        match &set.view {
            None => Ok(set),
            Some(name) => Ok(&self.view(name, role)?.binding.inventory),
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
                let view = self.view(name, role)?;
                let provider = self.rule(&view.binding.provider)?;
                if !set.files.is_empty()
                    || !set.optional_files.is_empty()
                    || !set.exclude.is_empty()
                {
                    return Err(format!(
                        "{id}: sets.{role}: view already supplies the inventory"
                    ));
                }
                if provider.provides.as_ref() != Some(contract)
                    || self.rule_worker(id)?.manifest.view_schemas.get(contract)
                        != self
                            .rule_worker(&view.binding.provider)?
                            .manifest
                            .view_schemas
                            .get(contract)
                {
                    return Err(format!(
                        "{id}: incompatible provider for {contract} in sets.{role}"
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
    pub(crate) fn text_view(&self, name: &str, capability: &str) -> Result<&ResolvedView, String> {
        let view = self.plugins.view(name, "reference")?;
        let provider = &view.binding.provider;
        let rule = self.plugins.rule(provider)?;
        if rule.provides.as_deref() != Some(capability)
            || self
                .plugins
                .rule_worker(provider)?
                .manifest
                .view_schemas
                .get(capability)
                != Some(&serde_json::json!({"type":"string"}))
            || rule.sets["reference"].requires != ["source"]
        {
            return Err(format!(
                "{name}: expected {capability} with string occurrences from source"
            ));
        }
        Ok(view)
    }

    pub(super) fn bound_views(&self, id: &str) -> impl Iterator<Item = (&str, &ResolvedView)> {
        self.settings()
            .rules
            .get(id)
            .and_then(|r| r.sets.as_ref())
            .into_iter()
            .flat_map(|sets| &sets.0)
            .filter_map(|(role, set)| {
                Some((
                    role.as_str(),
                    self.plugins.view(set.view.as_ref()?, role).ok()?,
                ))
            })
    }

    pub(crate) fn bound_view(&self, id: &str, role: &str) -> Option<&ResolvedView> {
        self.bound_views(id)
            .find(|(name, _)| *name == role)
            .map(|(_, view)| view)
    }

    pub(crate) fn view_info(&self, view: &ResolvedView) -> Option<serde_json::Value> {
        let provider = &view.binding.provider;
        let worker = self.plugins.rule_worker(provider).ok()?;
        let contract = self.rule_definition(provider).ok()?.provides.as_ref()?;
        Some(serde_json::json!({
            "provider": provider, "version":worker.manifest.version, "capability":contract,
            "binding":view.key,
        }))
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
