//! Structured generation with shared admission, accounting, and cancellation.
use std::{collections::BTreeMap, sync::Arc, time::Duration};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::Mutex;

use crate::{
    accounting::{Account, RequestContext},
    cache_diagnostics::Diagnostics,
    cancellation::Cancellation,
    decisions::DecisionOutcome,
};

/// Explicit generation limits and provider identity.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    /// Exact hosted model identifier.
    pub model: String,
    /// Chat-completions endpoint.
    pub endpoint: String,
    /// Output reservation, including reasoning tokens.
    pub max_tokens: u32,
    /// End-to-end timeout, including queueing.
    pub timeout_seconds: u64,
}

/// Complete structured response and provider provenance.
#[derive(Clone, Debug, Serialize)]
pub struct Generated {
    /// Parsed structured payload; domain validation remains the caller's job.
    pub value: Value,
    /// Provider-reported model identity.
    pub model: String,
    #[serde(skip)]
    cache_key: String,
    #[serde(skip)]
    pub(crate) cost_usd: f64,
}

/// Native host service. Clones share a bounded exact-input cache and request queue.
#[derive(Clone)]
pub struct Client {
    config: Config,
    key: String,
    http: reqwest::Client,
    account: Account,
    cache: Option<Arc<Mutex<BTreeMap<String, Generated>>>>,
}

impl Client {
    pub(crate) const fn config(&self) -> &Config {
        &self.config
    }

    /// Require a finite budget and sufficient output reservation before any call.
    /// # Errors
    /// Rejects invalid provider settings and accounting assumptions.
    pub fn new(key: &str, config: Config, account: Account) -> Result<Self, String> {
        if key.trim().is_empty()
            || config.model.trim().is_empty()
            || config.max_tokens == 0
            || config.max_tokens > 8192
            || !(1..=3600).contains(&config.timeout_seconds)
        {
            return Err("invalid generation settings or credentials".into());
        }
        let url = reqwest::Url::parse(&config.endpoint).map_err(|e| e.to_string())?;
        if !matches!(url.scheme(), "http" | "https") {
            return Err("generation requires HTTP or HTTPS".into());
        }
        // A plan can describe a conditional generator before the caller prices it.
        if !account.planning() {
            account.check_generation(&config.model, config.max_tokens)?;
        }
        Ok(Self {
            config,
            key: key.into(),
            http: reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .map_err(|e| e.to_string())?,
            account,
            cache: Some(Arc::default()),
        })
    }

    /// Bypass exact-response reuse and request coalescing for this client.
    #[must_use]
    pub fn without_cache(mut self) -> Self {
        self.cache = None;
        self
    }

    pub(crate) fn account(&self) -> &Account {
        &self.account
    }

    pub(crate) async fn discard(&self, generated: &Generated) {
        if let Some(cache) = &self.cache {
            cache.lock().await.remove(&generated.cache_key);
        }
    }

    /// Generate one schema-constrained action. State must include all dependencies.
    /// # Errors
    /// Preserves budget, timeout, cancellation, transport, and malformed output failures.
    pub async fn generate(
        &self,
        context: &RequestContext,
        prompt: &str,
        state: Value,
        schema: Value,
        cancel: &Cancellation,
    ) -> Result<DecisionOutcome<Generated>, String> {
        let body = self.body(prompt, &state, &schema)?;
        self.generate_body(context, body, cancel, None).await
    }

    pub(crate) async fn generate_body(
        &self,
        context: &RequestContext,
        body: Value,
        cancel: &Cancellation,
        diagnostics: Option<&Diagnostics>,
    ) -> Result<DecisionOutcome<Generated>, String> {
        let work = async {
            if self.account.planning() {
                self.account
                    .reserve(&self.config.model, &body, 0, context)?;
                return Ok(DecisionOutcome::Planned);
            }
            let pending = if let Some(cache) = &self.cache {
                let cache = cache.lock().await;
                let key = crate::decision_cache::digest(body.to_string().as_bytes());
                if let Some(value) = cache.get(&key) {
                    self.account
                        .cache_hit(context, None, Some(value.cost_usd))?;
                    return Ok(DecisionOutcome::Evaluated(value.clone()));
                }
                self.account.cache_miss()?;
                Some((cache, key))
            } else {
                None
            };
            let mut value = self.fetch(context, &body, diagnostics).await?;
            if let Some((mut cache, key)) = pending {
                if cache.len() >= 256 {
                    cache.clear();
                }
                value.cache_key.clone_from(&key);
                cache.insert(key, value.clone());
            }
            Ok(DecisionOutcome::Evaluated(value))
        };
        self.with_deadline(cancel, work).await
    }

    pub(crate) fn reuse_enabled(&self) -> bool {
        self.cache.is_some() && !self.account.planning()
    }

    pub(crate) fn body(
        &self,
        prompt: &str,
        state: &Value,
        schema: &Value,
    ) -> Result<Value, String> {
        let body = json!({"model": self.config.model, "max_tokens": self.config.max_tokens,
            "temperature": 0,  "provider": {"require_parameters": true},
            "messages": [{"role": "system", "content": prompt}, {"role": "user", "content": state.to_string()}],
            "response_format": {"type": "json_schema", "json_schema": {"name": "retrieval_action", "strict": true, "schema": schema}}});
        if body.to_string().len() > 262_144 {
            return Err("generation context exceeds 262144 bytes; nothing truncated".into());
        }
        Ok(body)
    }

    pub(crate) async fn fetch(
        &self,
        context: &RequestContext,
        body: &Value,
        diagnostics: Option<&Diagnostics>,
    ) -> Result<Generated, String> {
        let reservation = self.account.reserve(&self.config.model, body, 0, context)?;
        if let Some(diagnostics) = diagnostics {
            diagnostics.record(json!({"kind":"attempt","id":context.request_id,"attempt":0}));
        }
        let value = complete(
            &self.http,
            &self.config.endpoint,
            &self.key,
            &self.account,
            reservation,
            body,
        )
        .await?;
        jsonschema::validator_for(&body["response_format"]["json_schema"]["schema"])
            .map_err(|e| e.to_string())?
            .validate(&value.value)
            .map_err(|_| "generation violated action schema")?;
        Ok(value)
    }

    pub(crate) async fn with_deadline<T>(
        &self,
        cancel: &Cancellation,
        work: impl Future<Output = Result<T, String>>,
    ) -> Result<T, String> {
        tokio::select! {
            biased;
            () = cancel.wait() => Err("generation cancelled".into()),
            result = tokio::time::timeout(Duration::from_secs(self.config.timeout_seconds), work) => result.map_err(|_| "generation deadline exceeded")?,
        }
    }
}

pub(crate) async fn complete(
    http: &reqwest::Client,
    endpoint: &str,
    key: &str,
    account: &Account,
    reservation: usize,
    body: &Value,
) -> Result<Generated, String> {
    let mut response = http
        .post(endpoint)
        .bearer_auth(key)
        .json(body)
        .send()
        .await
        .map_err(|_| "generation transport failed; charge unknown")?;
    let status = response.status();
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| "generation response failed; charge unknown")?
    {
        if bytes.len() + chunk.len() > 131_072 {
            return Err("generation response exceeds 131072 bytes; charge unknown".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    let decoded: Option<Value> = serde_json::from_slice(&bytes).ok();
    let cost_usd = account.settle(reservation, decoded.as_ref())?;
    if !status.is_success() {
        return Err(format!("generation provider returned HTTP {status}"));
    }
    let value = decoded.ok_or("generation provider returned invalid JSON")?;
    let choices = value["choices"]
        .as_array()
        .ok_or("missing generation choices")?;
    if choices.len() != 1 || choices[0]["finish_reason"] != "stop" {
        return Err(
            if choices
                .first()
                .is_some_and(|choice| choice["finish_reason"] == "length")
            {
                "generation output token limit reached".into()
            } else {
                "generation requires one complete response".into()
            },
        );
    }
    let payload = choices[0]["message"]["content"]
        .as_str()
        .ok_or("missing generation content")?;
    Ok(Generated {
        cost_usd,
        cache_key: String::new(),
        value: serde_json::from_str(payload).map_err(|_| "malformed generation content")?,
        model: value["model"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .ok_or("missing generation model provenance")?
            .into(),
    })
}
