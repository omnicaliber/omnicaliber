//! Policy resolution for hosts that own a live browser session.
use crate::execution::applicability::Runner;
use crate::formats::InputKind;
use crate::plugins::Host;
use crate::rule_id::RuleId;
use crate::rules::catalog::Analysis;
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::Path};

impl Host {
    /// Resolve ordinary rule selections against a browser capture target.
    /// Browser modules run in the caller's live session; worker rules consume
    /// the retained HTML. This method reads manifests but executes no plugins.
    ///
    /// # Errors
    /// Rejects unknown rules, invalid options, unsupported native analyses, and
    /// missing browser modules before the caller opens the page.
    pub fn browser_plan(&self, path: &Path, selected: &[String]) -> Result<Value, String> {
        let path = std::path::absolute(path).map_err(|error| error.to_string())?;
        let effective = self.file_settings(Some(&path))?;
        let selection = self.configuration().select(Some(&path), selected)?;
        let chosen = selection.ids();
        let mut skipped = Vec::new();
        // A host that reads the plan as a configuration would turn these back on.
        let mut native: BTreeMap<_, _> = self
            .registry
            .definitions()
            .filter(|definition| definition.metadata().on_by_default)
            .map(|definition| definition.metadata().id().to_owned())
            .filter(|id| !chosen.iter().any(|chosen| chosen.as_str() == id))
            .map(|id| (id, json!({"enabled": false})))
            .collect();
        let mut by_rule = BTreeMap::new();
        let mut providers: BTreeMap<String, Value> = BTreeMap::new();
        let mut workers = Vec::new();
        for (id, settings) in effective.rules.iter().filter(|(id, _)| chosen.contains(id)) {
            if let Some(rule) = selection.builtin.iter().find(|rule| rule.id() == id) {
                let analysis = rule.metadata().analysis();
                let kind = match analysis {
                    Analysis::ImageAlt => InputKind::Website,
                    Analysis::ImagePixels => InputKind::Image,
                    Analysis::Svg | Analysis::SvgPixels => InputKind::Svg,
                    _ => InputKind::Html,
                };
                // `check` runs these rules on the text of any captured file.
                if analysis != Analysis::SourceText
                    && let Err(error) =
                        Runner::asynchronous(kind).validate(std::slice::from_ref(rule), false)
                {
                    if !rule.unrequested() {
                        return Err(error.to_string());
                    }
                    skipped.push(json!({"rule": id, "reason": error.reason}));
                    native.insert(id.clone(), json!({"enabled": false}));
                    continue;
                }
                by_rule.insert(id.clone(), analysis.id());
                native.insert(id.clone(), json!(settings));
                continue;
            }
            if let Some(module) = self.browser_module(id)? {
                let provider = providers.entry(module.id.clone()).or_insert_with(|| {
                    json!({"id": module.id, "version": module.version,
                        "module": module.path, "rules": {}, "severities": {}})
                });
                provider["rules"][id] = settings.effective_options().clone();
                if let Some(severity) = settings.severity {
                    provider["severities"][id] = json!(severity);
                }
            } else {
                if let Some(reason) = self.worker_rejection(Some(&path), &RuleId::new(id)?)? {
                    return Err(format!("{id}: {reason}"));
                }
                workers.push(id.clone());
            }
        }
        Ok(
            json!({"providers": providers.into_values().collect::<Vec<_>>(),
            "native": {"rules": native}, "analyses": by_rule, "workers": workers, "skipped": skipped}),
        )
    }
}
