//! Host-managed worker decisions share the native provider's admission and ledger.
#[cfg(not(target_arch = "wasm32"))]
use crate::{
    accounting::{RequestContext, context::SourceSnapshot},
    decisions::{DecisionOutcome, NoulQuestion},
    plugins::{Cancellation, Worker},
};
use crate::{decisions::OpenRouter, plugins::Host};
#[cfg(not(target_arch = "wasm32"))]
use serde_json::{Value, json};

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
    /// The run's shared provider, attributed to one checked file.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn model_provider(
        &self,
        artifact: &str,
        cancellation: &Cancellation,
    ) -> Option<OpenRouter> {
        self.models.as_ref().map(|models| {
            models
                .provider
                .clone()
                .with_artifact(artifact)
                .with_cancellation(cancellation.clone())
        })
    }

    /// Attach the run's shared provider after selection, without exposing credentials.
    #[must_use]
    pub fn with_models(mut self, models: ModelService) -> Self {
        self.models = Some(models);
        self
    }

    /// Serve one semantic check's decisions, attributed to its rule and inputs.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn decisions_for(
        &self,
        worker: &Worker,
        request: &Value,
        artifact: &str,
    ) -> Result<Decisions, String> {
        let service = self
            .models
            .as_ref()
            .ok_or("selected rule requires host model services")?;
        let rule = format!(
            "{}/{}",
            worker.manifest.id,
            request["export"].as_str().ok_or("missing export")?
        );
        let mut context = RequestContext::new(artifact, &rule);
        for (name, input) in request["inputs"]
            .as_object()
            .ok_or("missing callback inputs")?
        {
            context.sources.insert(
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
        Ok(Decisions {
            provider: service.provider.clone(),
            context,
        })
    }
}

/// Answers the decisions that one semantic check asks for.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) struct Decisions {
    provider: OpenRouter,
    context: RequestContext,
}

#[cfg(not(target_arch = "wasm32"))]
impl Decisions {
    pub(crate) async fn answer(&self, message: Value) -> Result<Value, String> {
        let call: crate::plugins::protocol::DecisionCall =
            serde_json::from_value(message).map_err(|e| format!("invalid model callback: {e}"))?;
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
        match self
            .provider
            .decide_with_context(&self.context, json!(call.state), &questions)
            .await
            .map_err(|e| e.to_string())?
        {
            DecisionOutcome::Evaluated(answers) => {
                Ok(json!({"answers": answers, "model": self.provider.model()}))
            }
            DecisionOutcome::Planned => Err("model callback was not evaluated".into()),
        }
    }
}
