//! Policy resolution for hosts that own a live browser session.
use crate::execution::applicability::Runner;
use crate::formats::InputKind;
use crate::plugins::Host;
use crate::rules::catalog::Analysis;
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::Path};

impl Host {
    /// Resolve ordinary policy selections against a browser capture target.
    /// Browser modules run in the caller's live session; worker rules consume
    /// the retained HTML. This method reads manifests but executes no plugins.
    ///
    /// # Errors
    /// Rejects unknown rules, invalid options, unsupported native analyses, and
    /// missing browser modules before the caller opens the page.
    pub fn browser_plan(&self, path: &Path, selected: &[String]) -> Result<Value, String> {
        let effective = self.effective(path, selected)?;
        let mut native = BTreeMap::new();
        let mut analyses = BTreeMap::new();
        let mut providers: BTreeMap<String, Value> = BTreeMap::new();
        let mut workers = Vec::new();
        for (id, options) in effective {
            if id.starts_with("omnicaliber/") {
                let rule = self
                    .registry
                    .get(&id)
                    .ok_or("unknown built-in rule")?
                    .metadata();
                let kind = match rule.analysis() {
                    Analysis::ImageAlt => InputKind::Website,
                    Analysis::ImagePixels => InputKind::Image,
                    Analysis::Svg | Analysis::SvgPixels => InputKind::Svg,
                    _ => InputKind::Html,
                };
                let config = self.builtin_config(&id, &options)?;
                Runner::asynchronous(kind)
                    .validate(&config.select(&self.registry, &[])?, false, false)
                    .map_err(|e| e.to_string())?;
                analyses.insert(id.clone(), rule.analysis().id());
                native.insert(id, options);
                continue;
            }
            if let Some(module) = self.browser_module(&id)? {
                let provider = providers.entry(module.id.clone()).or_insert_with(|| {
                    json!({"id": module.id, "version": module.version,
                        "module": module.path, "rules": {}})
                });
                provider["rules"][id] = options;
            } else {
                self.inspect(&[path.to_path_buf()], std::slice::from_ref(&id))?;
                workers.push(id);
            }
        }
        Ok(
            json!({"protocol": 1, "providers": providers.into_values().collect::<Vec<_>>(),
            "native": {"rules": native}, "analyses": analyses, "workers": workers}),
        )
    }
}
