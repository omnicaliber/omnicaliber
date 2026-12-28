//! Pangram tasks share the run's admission ledger and never retry a paid submission.
use super::{Backend, DecisionOutcome, OpenRouter, OpenRouterConfig};
use crate::execution::ExecutionError;
use serde_json::{Value, json};
use std::time::Duration;

pub(super) fn client(key: &str, mut settings: OpenRouterConfig) -> Result<OpenRouter, String> {
    if key.trim().is_empty() {
        return Err("missing PANGRAM_API_KEY".into());
    }
    let mut header =
        reqwest::header::HeaderValue::from_str(key).map_err(|_| "invalid PANGRAM_API_KEY")?;
    header.set_sensitive(true);
    let mut headers = reqwest::header::HeaderMap::new();
    headers.insert("x-api-key", header);
    let http = reqwest::Client::builder()
        .default_headers(headers)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| "cannot build Pangram client")?;
    settings.model = "pangram-4.1+pangram-image-1".into();
    OpenRouter::with_backend(settings, Backend::Pangram(http), "pangram")
}

async fn send(request: reqwest::RequestBuilder) -> Result<Value, String> {
    let response = request
        .send()
        .await
        .map_err(|_| "Pangram transport failure")?;
    if !response.status().is_success() {
        return Err(format!("Pangram HTTP {}", response.status()));
    }
    response
        .json()
        .await
        .map_err(|_| "invalid Pangram JSON".into())
}

async fn submit(http: &reqwest::Client, body: &Value) -> Result<Value, String> {
    let url = match body["model"].as_str() {
        Some("pangram-4.1") => "https://text.external-api.pangram.com/task",
        Some("pangram-image-1") => "https://image.external-api.pangram.com/v1/tasks",
        _ => return Err("unknown Pangram model".into()),
    };
    let submission = send(http.post(url).json(body)).await?;
    let id = submission["task_id"]
        .as_str()
        .filter(|id| {
            !id.is_empty()
                && id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        })
        .ok_or("invalid Pangram task ID")?;
    let poll = format!("{url}/{id}");
    loop {
        tokio::time::sleep(Duration::from_millis(500)).await;
        let result = send(http.get(&poll)).await?;
        if result.get("task_id").is_some_and(|task| task != id) {
            return Err("Pangram task ID mismatch".into());
        }
        match result["stage"].as_str() {
            Some("STAGE_SUCCESS" | "STAGE_FAILED") => return Ok(result),
            Some(stage) if stage.starts_with("STAGE_") => (),
            _ => return Err("invalid Pangram task stage".into()),
        }
    }
}

use crate::{
    accounting::{Account, RequestContext},
    decision_cache::{Cached, Sharing, digest},
};
use serde::{Deserialize, Serialize};
use std::ops::Range;

/// A score over a UTF-8 range of the submitted prose, independent of source markup.
#[derive(Clone, Serialize, Deserialize)]
pub struct Passage {
    /// Byte offsets in the decoded view.
    pub range: Range<usize>,
    /// Probabilities for human, assisted and generated prose, respectively.
    pub probabilities: [f64; 3],
}

/// Detection evidence without input text, thumbnails or file coordinates.
#[derive(Clone, Serialize, Deserialize)]
pub struct Detection {
    /// Provider model version.
    pub version: String,
    /// Scored passages for a prose request.
    pub passages: Vec<Passage>,
    /// Whole-image likelihood for a PNG request.
    pub image_likelihood: Option<f64>,
    /// Omitted or invalid passages prevent caching.
    #[serde(skip)]
    pub errors: Vec<String>,
}

impl Detection {
    fn trial_scores(&self) -> Vec<(String, f64)> {
        if let Some(score) = self.image_likelihood {
            return vec![("image_likelihood".into(), score)];
        }
        self.passages
            .iter()
            .flat_map(|passage| {
                let [_, assisted, generated] = passage.probabilities;
                [
                    ("generated".into(), generated),
                    (
                        "generated_or_assisted".into(),
                        (generated + assisted).min(1.0),
                    ),
                ]
            })
            .collect()
    }

    pub(crate) fn valid_scores(&self) -> bool {
        valid_version(&self.version)
            && match self.image_likelihood {
                Some(score) => self.passages.is_empty() && (0.0..=1.0).contains(&score),
                None => {
                    !self.passages.is_empty()
                        && self
                            .passages
                            .iter()
                            .all(|p| valid_probabilities(p.probabilities))
                }
            }
    }

    fn parse(input: DetectionInput<'_>, value: &Value) -> Result<Self, String> {
        let version = value["version"]
            .as_str()
            .filter(|v| valid_version(v))
            .ok_or("invalid Pangram version")?;
        let mut result = Self {
            version: version.into(),
            passages: Vec::new(),
            image_likelihood: None,
            errors: Vec::new(),
        };
        match input {
            DetectionInput::Png(_) => {
                result.image_likelihood = Some(
                    value["ai_likelihood"]
                        .as_f64()
                        .filter(|p| (0.0..=1.0).contains(p))
                        .ok_or("Pangram returned no valid numeric image likelihood")?,
                );
            }
            DetectionInput::Prose(text) => {
                let analyzed = value["text"].as_str().ok_or("missing Pangram text")?;
                let offsets = character_offsets(text, analyzed)?;
                let windows = value["windows"]
                    .as_array()
                    .filter(|w| !w.is_empty())
                    .ok_or("missing Pangram windows")?;
                for window in windows {
                    match passage(window, &offsets) {
                        Ok(passage) => result.passages.push(passage),
                        Err(error) => result.errors.push(error.into()),
                    }
                }
                if !result.covers(text) {
                    result.errors.push("Pangram left prose unchecked".into());
                }
            }
        }
        Ok(result)
    }

    fn covers(&self, text: &str) -> bool {
        let mut end = 0;
        for p in &self.passages {
            if text
                .get(p.range.clone())
                .is_none_or(|s| s.trim().is_empty())
                || (p.range.start > end && !text[end..p.range.start].trim().is_empty())
            {
                return false;
            }
            end = end.max(p.range.end);
        }
        text[end..].trim().is_empty()
    }
}

fn valid_version(version: &str) -> bool {
    !version.trim().is_empty()
        && version.len() <= 80
        && version
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || " .-_".contains(c))
}

fn valid_probabilities(scores: [f64; 3]) -> bool {
    scores.iter().all(|p| (0.0..=1.0).contains(p))
        && (scores.iter().sum::<f64>() - 1.0).abs() <= 0.0001
}

fn passage(window: &Value, offsets: &[usize]) -> Result<Passage, &'static str> {
    let offset = |name: &str| {
        window[name]
            .as_u64()
            .and_then(|i| usize::try_from(i).ok())
            .and_then(|i| offsets.get(i))
            .copied()
            .ok_or("invalid Pangram character offsets")
    };
    let range = offset("start_index")?..offset("end_index")?;
    let probabilities = serde_json::from_value(window["class_probabilities"].clone())
        .map_err(|_| "missing Pangram class probabilities")?;
    if range.is_empty() || !valid_probabilities(probabilities) {
        return Err("invalid Pangram passage or probabilities");
    }
    Ok(Passage {
        range,
        probabilities,
    })
}

fn character_offsets(original: &str, analyzed: &str) -> Result<Vec<usize>, &'static str> {
    let mut source = original.char_indices().filter(|(_, c)| !c.is_whitespace());
    let mut offsets = Vec::new();
    for c in analyzed.chars() {
        if c.is_whitespace() {
            offsets.push(usize::MAX);
        } else if let Some((byte, expected)) = source.next()
            && c == expected
        {
            offsets.push(byte);
        } else {
            return Err("Pangram changed the prose, so window offsets cannot be verified");
        }
    }
    if source.next().is_some() {
        return Err("Pangram truncated the prose");
    }
    offsets.push(original.len());
    for i in (0..offsets.len() - 1).rev() {
        if offsets[i] == usize::MAX {
            offsets[i] = offsets[i + 1];
        }
    }
    Ok(offsets)
}

/// One billable detection input.
#[derive(Clone, Copy)]
pub enum DetectionInput<'a> {
    /// Decoded prose, billed by word count.
    Prose(&'a str),
    /// Original encoded PNG, billed per image.
    Png(&'a [u8]),
}

impl DetectionInput<'_> {
    fn model(self) -> &'static str {
        match self {
            Self::Prose(_) => "pangram-4.1",
            Self::Png(_) => "pangram-image-1",
        }
    }

    fn units(self) -> Result<u32, String> {
        match self {
            Self::Prose(text) => {
                u32::try_from(text.split_whitespace().count()).map_err(|_| "too many words".into())
            }
            Self::Png(_) => Ok(0),
        }
    }

    fn reserve(self, account: &Account, context: &RequestContext) -> Result<usize, String> {
        account.reserve_units(
            self.model(),
            f64::from(self.units()?.div_ceil(100)) * 100.0,
            0,
            context,
        )
    }

    fn body(self) -> Value {
        let model = self.model();
        match self {
            Self::Prose(text) => json!({"model":model,"text":text,"public_dashboard_link":false}),
            Self::Png(bytes) => {
                use base64::Engine as _;
                json!({"model":model,"image_b64":base64::engine::general_purpose::STANDARD.encode(bytes)})
            }
        }
    }
}

impl OpenRouter {
    /// Reuse detection evidence or reserve the task cost before submission.
    /// # Errors
    /// Requires the Pangram provider and a budget with the selected model's rate.
    pub async fn detect_ai(
        &self,
        rule: &str,
        input: DetectionInput<'_>,
    ) -> Result<DecisionOutcome<Detection>, ExecutionError> {
        let context = self.request_context(rule);
        let Backend::Pangram(http) = &self.backend else {
            return Err("set decisions.provider to pangram for AI detection".into());
        };
        if self.cassette.is_some() {
            return Err("Pangram does not support decision cassettes".into());
        }
        let account = self.account.as_ref().ok_or("Pangram requires --budget")?;
        account.check_model(input.model())?;
        if account.planning() {
            input.reserve(account, &context)?;
            return Ok(DecisionOutcome::Planned);
        }
        let work = self.detection_lookup(account, &context, input, || async {
            let _permit = self
                .shared
                .slots
                .acquire()
                .await
                .map_err(|_| "Pangram queue closed")?;
            let id = input.reserve(account, &context)?;
            if let Some(d) = &self.diagnostics {
                d.record(json!({"kind":"attempt","id":context.request_id,"attempt":0}));
            }
            let value = submit(http, &input.body()).await?;
            let cost = account.settle(id, None)?;
            if value["stage"] == "STAGE_FAILED" {
                return Err("Pangram task failed".into());
            }
            let detection = Detection::parse(input, &value)?;
            Ok((detection, cost))
        });
        let deadline =
            tokio::time::timeout(Duration::from_secs(self.settings.timeout_seconds), work);
        let result = match &self.cancel {
            None => deadline.await,
            Some(cancel) => tokio::select! {
                biased;
                () = cancel.wait() => return Err(ExecutionError::from("Pangram check cancelled").for_caller(&context)),
                result = deadline => result,
            },
        };
        result
            .unwrap_or_else(|_| Err("Pangram deadline exceeded".into()))
            .map(DecisionOutcome::Evaluated)
            .map_err(|error| error.for_caller(&context))
    }

    async fn detection_lookup<F, Fut>(
        &self,
        account: &Account,
        context: &RequestContext,
        input: DetectionInput<'_>,
        fetch: F,
    ) -> Result<Detection, ExecutionError>
    where
        F: Fn() -> Fut,
        Fut: std::future::Future<Output = Result<(Detection, f64), String>>,
    {
        if let Some(d) = &self.diagnostics {
            let data = match input {
                DetectionInput::Prose(text) => text.as_bytes(),
                DetectionInput::Png(bytes) => bytes,
            };
            d.decision(
                context,
                self.cache.as_ref().map(|c| c.namespace.as_str()),
                "pangram-v1",
                &json!({"model":input.model(),"state":digest(data)}),
            );
        }
        let Some(cache) = &self.cache else {
            let (detection, _) = fetch()
                .await
                .map_err(|e| ExecutionError::from_request(e, context))?;
            account.record_decision(context, || detection.trial_scores());
            return Ok(detection);
        };
        let bytes = match input {
            DetectionInput::Prose(text) => text.as_bytes(),
            DetectionInput::Png(bytes) => bytes,
        };
        let key = cache.key("pangram-v1", &json!([input.model(), digest(bytes)]));
        let observation = cache
            .trace
            .as_ref()
            .map(|t| t.begin(context, &key, Sharing::None))
            .transpose()?;
        let result = cache
            .lookup(key, context, Sharing::None, Some(account), || async {
                let (detection, cost) = fetch()
                    .await
                    .map_err(|e| ExecutionError::from_request(e, context))?;
                cache.price_miss(cost)?;
                Ok((Cached::Detection { detection }, Some(cost)))
            })
            .await
            .and_then(|(value, hit)| {
                let Cached::Detection { detection } = value else {
                    return Err("invalid Pangram cache response".into());
                };
                let reused = hit.is_some();
                if let Some(hit) = hit {
                    let valid = match input {
                        DetectionInput::Prose(text) => {
                            detection.image_likelihood.is_none() && detection.covers(text)
                        }
                        DetectionInput::Png(_) => detection.image_likelihood.is_some(),
                    };
                    if !valid {
                        return Err("invalid cached Pangram evidence".into());
                    }
                    cache.record_hit(&hit)?;
                    account.cache_hit(context, hit.origin, hit.cost)?;
                }
                Ok((detection, reused))
            });
        if let (Some(trace), Some(id)) = (&cache.trace, observation) {
            let outcome = match &result {
                Ok((_, true)) => "hit",
                Ok((detection, false)) if detection.errors.is_empty() => "write",
                _ => "failure",
            };
            if let Err(error) = trace.finish(id, outcome, None) {
                return Err(super::trace_failure(result.err(), error));
            }
        }
        result.map(|(detection, _)| detection)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        accounting::Assumptions, artifacts::markdown::Document, decision_cache::DecisionCache,
    };

    #[test]
    fn maps_unicode_windows_across_whitespace_and_rejects_lost_text() -> Result<(), String> {
        let original = "  Café\n\n  茶";
        let offsets = character_offsets(original, "Café 茶")?;
        let mut window =
            json!({"start_index":5,"end_index":6,"class_probabilities":[0.05,0.90,0.05]});
        assert_eq!(&original[passage(&window, &offsets)?.range], "茶");
        assert!(passage(&window, &[0, 1]).is_err());
        assert!(character_offsets(original, "Café").is_err());
        assert!(character_offsets(original, "Cafe 茶").is_err());
        for invalid in [[1.0, 0.0, 1.0], [-0.1, 0.1, 1.0], [0.0, f64::NAN, 1.0]] {
            window["class_probabilities"] = json!(invalid);
            assert!(passage(&window, &offsets).is_err());
        }
        Ok(())
    }

    #[tokio::test]
    async fn uncached_detection_records_both_passage_scores()
    -> Result<(), Box<dyn std::error::Error>> {
        let account = Account::new(
            Assumptions::parse(include_str!("../../examples/docs/pangram/budget.json"))?,
            false,
        )?;
        let (trial, observations) = account.trial();
        let provider = client("test", OpenRouterConfig::default())?;
        let context = RequestContext::new("post.md", "test");
        let input = DetectionInput::Prose("Café tea");
        provider.detection_lookup(&trial,&context,input,|| async {
            Ok((Detection::parse(input, &json!({
                "version":"4.1","text":"Café tea","windows":[
                    {"start_index":0,"end_index":8,"class_probabilities":[0.25,0.25,0.5]}
                ]
            }))?,0.0))
        }).await.map_err(|e| e.to_string())?;
        let crate::accounting::TrialObservation::Decision(rule, scores) =
            observations.try_recv()?
        else {
            return Err("expected a detection".into());
        };
        assert_eq!(rule.rule_id, "test");
        assert_eq!(
            scores,
            vec![
                ("generated".into(), 0.5),
                ("generated_or_assisted".into(), 0.75)
            ]
        );
        Ok(())
    }

    #[tokio::test]
    async fn replay_never_submits() -> Result<(), Box<dyn std::error::Error>> {
        let tape = tempfile::NamedTempFile::new()?;
        std::fs::write(tape.path(), r#"{"namespace":"test","entries":{}}"#)?;
        let account = Account::new(
            Assumptions::parse(include_str!("../../examples/docs/pangram/budget.json"))?,
            false,
        )?;
        let provider = client("test", OpenRouterConfig::default())?
            .with_account(account.clone())?
            .with_cassette(crate::decision_cassette::Cassette::replay(tape.path())?);
        let error = provider
            .detect_ai("test", DetectionInput::Prose("private"))
            .await
            .err()
            .ok_or("expected cassette rejection")?;
        assert!(error.to_string().contains("cassette"));
        assert!(account.report()?.entries.is_empty());
        Ok(())
    }

    #[tokio::test]
    async fn reuse_view_across_restarts_before_admission() -> Result<(), Box<dyn std::error::Error>>
    {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("decisions.sqlite3");
        let assumptions =
            Assumptions::parse(include_str!("../../examples/docs/pangram/budget.json"))?;
        let provider = client("test", OpenRouterConfig::default())?;
        for (index, source) in ["Café tea", "\n\n**Café** tea", "Other tea"]
            .iter()
            .enumerate()
        {
            let view = Document::parse(source).prose();
            let cache = DecisionCache::open(&path, Duration::from_secs(60), "test").await?;
            let mut rates = assumptions.clone();
            if index > 0 {
                rates.budget_usd = Some(0.0);
            }
            let account = Account::new(rates, false)?;
            let context = RequestContext::new("post.md", "test");
            let input = DetectionInput::Prose(view.text());
            let client = provider.clone().with_cache(cache);
            let result = client.detection_lookup(&account,&context,input,|| async {
                let id = input.reserve(&account,&context)?;
                let cost = account.settle(id,None)?;
                Ok((Detection::parse(input, &json!({
                    "version":"4.1","text":"Café tea","windows":[
                        {"start_index":0,"end_index":8,"class_probabilities":[0.01,0.02,0.97]}
                    ]
                }))?,cost))
            }).await;
            let report = account.report()?;
            if index == 2 {
                assert!(result.is_err());
                assert_eq!(report.budget_skipped, 1);
            } else {
                let detection = result.map_err(|e| e.to_string())?;
                let location = view.occurrence(detection.passages[0].range.clone())?;
                assert_eq!(location.spans[0].start, index * 4);
                assert_eq!(report.entries.len(), 1 - index);
                assert_eq!(report.cached_decisions, index);
                assert_eq!(report.cache_savings.hits, index);
            }
        }
        let stored: String = rusqlite::Connection::open(path)?.query_row(
            "SELECT value FROM decisions_v1",
            [],
            |row| row.get(0),
        )?;
        assert!(!stored.contains("Café") && !stored.contains("post.md"));
        Ok(())
    }
}
