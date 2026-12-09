//! Host-managed worker decisions share the native provider's admission and ledger.
use crate::{
    accounting::{RequestContext, context::SourceSnapshot},
    decisions::{DecisionOutcome, NoulQuestion, OpenRouter},
    plugins::{Cancellation, Host, Worker},
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    time::Duration,
};

/// One metered provider shared by all selected checks in a host run.
pub struct ModelService {
    pub(crate) provider: OpenRouter,
}
impl ModelService {
    /// Require accounting before enabling any custom or built-in paid dispatch.
    /// # Errors
    /// Rejects unmetered, planning, and attached-verifier providers.
    pub fn new(provider: OpenRouter) -> Result<Self, String> {
        if provider.verifier().is_some() {
            return Err("host model services require a single decision provider; attached verifiers are unsupported".into());
        }
        if !provider.metered() {
            return Err(
                "host model calls require an execution account with price assumptions".into(),
            );
        }
        Ok(Self { provider })
    }
}
impl Host {
    pub(crate) fn builtin_provider(
        &self,
        path: &Path,
        source: &str,
        cancellation: &Cancellation,
    ) -> Option<OpenRouter> {
        self.models.as_ref().map(|models| {
            let snapshot = crate::artifacts::evidence::Snapshot::new(source.as_bytes());
            models
                .provider
                .clone()
                .with_artifact(path.display().to_string())
                .with_sources(std::collections::BTreeMap::from([(
                    "primary".into(),
                    crate::accounting::context::SourceSnapshot {
                        role: "primary".into(),
                        path: path.display().to_string(),
                        digest: snapshot.digest().to_owned(),
                        byte_length: source.len() as u64,
                    },
                )]))
                .with_cancellation(cancellation.clone())
        })
    }

    /// Attach the run's shared provider after selection, without exposing credentials.
    #[must_use]
    pub fn with_models(mut self, models: ModelService) -> Self {
        self.models = Some(models);
        self
    }

    /// Determine whether selected work needs model configuration; executes no workers.
    /// # Errors
    /// Returns invalid selection or applicability errors.
    pub fn needs_models(&self, paths: &[PathBuf], selected: &[String]) -> Result<bool, String> {
        self.inspect(paths, selected)?;
        for path in paths {
            for (id, options) in self.effective(path, selected)? {
                if id.starts_with("omnicaliber/") {
                    if self
                        .builtin_config(&id, &options)?
                        .select(&self.registry, &[])?
                        .iter()
                        .any(|rule| rule.metadata().needs_decision_model())
                    {
                        return Ok(true);
                    }
                } else if !self.rule_definition(&id)?.services.is_empty() {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    pub(crate) async fn model_conversation(
        &self,
        executable: &Path,
        arguments: &[String],
        worker: &Worker,
        request: &Value,
        cancellation: &Cancellation,
        artifact: &str,
    ) -> Result<String, String> {
        let service = self
            .models
            .as_ref()
            .ok_or("selected rule requires host model services")?;
        let rule = format!(
            "{}/{}",
            worker.manifest.id,
            request["export"].as_str().ok_or("missing export")?
        );
        let mut sources = BTreeMap::new();
        for (name, input) in request["inputs"]
            .as_object()
            .ok_or("missing callback inputs")?
        {
            sources.insert(
                name.clone(),
                SourceSnapshot {
                    role: input["source"]["role"]
                        .as_str()
                        .ok_or("missing source role")?
                        .into(),
                    path: input["source"]["path"]
                        .as_str()
                        .ok_or("missing source path")?
                        .into(),
                    digest: input["snapshot"]["digest"]
                        .as_str()
                        .ok_or("missing snapshot digest")?
                        .into(),
                    byte_length: input["snapshot"]["byte_length"]
                        .as_u64()
                        .ok_or("missing snapshot length")?,
                },
            );
        }
        let conversation = crate::adapter_process::converse(
            executable,
            arguments,
            request,
            Duration::from_millis(self.timeout_ms()),
            |message| {
                let mut context = RequestContext::new(artifact, &rule);
                context.sources = sources.clone();
                let provider = &service.provider;
                async move {
                    let call: crate::plugins::protocol::DecisionCall =
                        serde_json::from_value(message)
                            .map_err(|e| format!("invalid model callback: {e}"))?;
                    if call.operation != "decide@1"
                        || call.questions.is_empty()
                        || call.questions.len() > 64
                        || call
                            .questions
                            .values()
                            .any(|question| question.trim().is_empty())
                    {
                        return Err("decide@1 requires 1 to 64 nonblank yes/no questions".into());
                    }
                    let questions = call
                        .questions
                        .iter()
                        .map(|(id, instructions)| (id.clone(), NoulQuestion::new(instructions)))
                        .collect();
                    match provider
                        .decide_with_context(&context, json!(call.state), &questions)
                        .await
                        .map_err(|e| e.to_string())?
                    {
                        DecisionOutcome::Evaluated(answers) => {
                            Ok(json!({"answers": answers, "model": provider.model()}))
                        }
                        DecisionOutcome::Planned => Err("model callback was not evaluated".into()),
                    }
                }
            },
        );
        tokio::select! {
            result = conversation => result,
            () = cancellation.wait() => Err("semantic worker cancelled".into()),
        }
    }
}
