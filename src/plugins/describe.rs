//! Describes worker rules and run-wide plugin settings without starting a
//! program. Everything here comes from the configuration and the manifests.
use super::Host;
use crate::{
    describe::{PluginDescription, RuleDescription, RunSettings},
    extractors::ConfiguredPrograms,
    formats::Format,
    severity::Severity,
};
use std::path::Path;

impl Host {
    /// Describe the enabled rules for an absolute input path, or the base rules
    /// for `None`. `selected` restricts them, unless it's empty.
    ///
    /// # Errors
    /// Rejects relative paths, invalid merged rules, and disabled or unknown
    /// selections.
    pub fn describe(
        &self,
        path: Option<&Path>,
        selected: &[String],
    ) -> Result<Vec<RuleDescription>, String> {
        let (config, mut sources) = self.config.describe_config(path)?;
        let policy = config.finding_policy(self.config.registry());
        let mut rules = self
            .config
            .describe_builtins(path, selected, &policy, &mut sources)?;
        if let Some(path) = path
            && let Ok(Format::Configured(format)) =
                self.config.format(self.named_format.as_deref(), Some(path))
            && let Some(reason) = self.adapter_unavailable(format)
        {
            for rule in &mut rules {
                rule.unavailable = Some(reason.clone());
            }
        }
        for worker in self.config.select(path, selected)?.plugin_rules() {
            let id = worker.id().as_str();
            let settings = config
                .rules
                .get(id)
                .ok_or_else(|| format!("{id}: the rule has no configuration entry"))?;
            let manifest = &self.plugins.rule_worker(id)?.manifest;
            let severity = policy.severity(id);
            let template = self.plugins.rule(id)?.guidance.as_deref();
            rules.push(RuleDescription {
                id: id.to_owned(),
                source: sources.remove(id),
                severity: severity.id().to_owned(),
                blocks: severity == Severity::Error,
                allow_inline_suppression: settings.allow_inline_suppression,
                analysis: None,
                // A worker can open any file, and this host can't see which.
                locality: crate::rules::Locality::Project.id().to_owned(),
                services: self.services(worker)?.iter().collect(),
                confidence_threshold: None,
                requires: settings.requires.as_ref().map(ToString::to_string),
                derivations: None,
                options: settings.effective_options().clone(),
                plugin: Some(PluginDescription {
                    id: manifest.id.clone(),
                    version: manifest.version.clone(),
                }),
                projections: settings
                    .projections
                    .as_ref()
                    .map(serde_json::to_value)
                    .transpose()
                    .map_err(|error| error.to_string())?,
                sets: settings
                    .sets
                    .as_ref()
                    .map(serde_json::to_value)
                    .transpose()
                    .map_err(|error| error.to_string())?,
                unavailable: self.unavailable(id)?,
                has_guidance_template: template.is_some(),
                guidance: crate::describe::guidance(template, settings.effective_options()),
                summary: None,
                rationale: None,
                fix: None,
                limitations: Vec::new(),
            });
        }
        Ok(rules)
    }

    /// Why this host can't run a worker rule, if it can't.
    fn unavailable(&self, id: &str) -> Result<Option<String>, String> {
        match self.programs {
            ConfiguredPrograms::Blocked { hint } => self.blocked_rule(id, hint).map(Some),
            ConfiguredPrograms::Allowed => Ok(None),
        }
    }

    fn manifests(&self) -> Vec<serde_json::Value> {
        self.plugins
            .workers
            .values()
            .map(|worker| {
                serde_json::json!({
                    "manifest": worker.manifest,
                    "timeout_seconds": worker.timeout.as_secs(),
                })
            })
            .collect()
    }

    /// The settings that apply to every file of a run.
    ///
    /// # Errors
    /// Reports a setting that can't be serialized.
    pub fn run_settings(&self) -> Result<RunSettings, String> {
        let settings = self.settings();
        let json = |value: Result<serde_json::Value, serde_json::Error>| {
            value.map_err(|error| error.to_string())
        };
        Ok(RunSettings {
            formats: json(serde_json::to_value(&settings.formats))?,
            adapters: json(serde_json::to_value(&settings.adapters))?,
            sources: json(serde_json::to_value(&settings.sources))?,
            reporter: json(serde_json::to_value(&settings.reporter))?,
            source_memory_mib: settings.source_memory_mib,
            plugins: self.manifests(),
        })
    }
}
