//! Assumption-based planning and shared, best-effort USD admission budgets.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

pub mod context;
pub use context::RequestContext;
pub(crate) use context::next_identity;

/// A caller served by reuse, without a new charge.
#[derive(Clone, Debug, Serialize)]
pub struct Reuse {
    /// Caller receiving the cached answer.
    pub context: RequestContext,
    /// In-process origin; absent for answers loaded from disk.
    pub origin: Option<RequestContext>,
    /// Cost of the original successful attempt, if known.
    pub estimated_savings_usd: Option<f64>,
}

/// Historical cost of reused results, separate from this run's spend.
#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct CacheSavings {
    /// Successful lookups served without dispatch.
    pub hits: usize,
    /// Lookups that needed a fresh result, including failed fetches.
    pub misses: usize,
    /// Share of lookups served by reuse, absent without lookups.
    pub hit_rate_percent: Option<f64>,
    /// Estimated savings as a share of spend plus savings.
    pub savings_percent: Option<f64>,
    /// Hits for which the original attempt has no price.
    pub unpriced_hits: usize,
    /// Sum over priced hits. Absent when no hit has a price.
    pub estimated_savings_usd: Option<f64>,
}

#[allow(clippy::cast_precision_loss, reason = "percentages are approximate")]
pub(crate) fn percentage(part: usize, total: usize) -> Option<f64> {
    (total != 0).then(|| part as f64 / total as f64 * 100.0)
}

impl CacheSavings {
    pub(crate) fn summary(mut self, spend: Option<f64>) -> Self {
        let lookups = self.hits + self.misses;
        self.hit_rate_percent = percentage(self.hits, lookups);
        if let Some(spend) = spend
            && self.unpriced_hits == 0
            && lookups > 0
        {
            let saved = self.estimated_savings_usd.unwrap_or_default();
            let total = spend + saved;
            self.savings_percent =
                (total.is_finite() && total > 0.0).then(|| saved / total * 100.0);
        }
        self
    }

    pub(crate) fn record(&mut self, cost: Option<f64>) {
        self.hits += 1;
        if let Some(cost) = cost {
            *self.estimated_savings_usd.get_or_insert(0.0) += cost;
        } else {
            self.unpriced_hits += 1;
        }
    }
}

/// Versioned prices and workload assumptions supplied by the caller.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Assumptions {
    /// Human-readable source and effective date, preserved in reports.
    pub source: String,
    /// Optional best-effort run limit in USD.
    pub budget_usd: Option<f64>,
    /// Prices keyed by exact provider model ID.
    pub models: BTreeMap<String, ModelAssumptions>,
}
/// Prices and estimates for one model. All prices are USD.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ModelAssumptions {
    /// Fixed charge per HTTP attempt.
    pub per_request: f64,
    /// Price per million input tokens.
    pub input_per_million: f64,
    /// Price per million output tokens.
    pub output_per_million: f64,
    /// Serialized request bytes per estimated input token.
    pub bytes_per_token: f64,
    /// Expected output tokens per request.
    pub output_tokens: f64,
}
impl ModelAssumptions {
    fn tokens(&self, body: &Value) -> f64 {
        #[allow(clippy::cast_precision_loss, reason = "token counts are approximate")]
        let bytes = body.to_string().len() as f64;
        (bytes / self.bytes_per_token).ceil()
    }

    fn estimate(&self, tokens: f64) -> f64 {
        self.per_request
            + (tokens * self.input_per_million + self.output_tokens * self.output_per_million)
                / 1_000_000.0
    }
}

impl Assumptions {
    /// Parse JSON5, including comments, and validate every entry.
    /// # Errors
    /// Rejects unknown fields, missing models, and invalid numeric assumptions.
    pub fn parse(source: &str) -> Result<Self, String> {
        let assumptions: Self =
            json5::from_str(source).map_err(|e| format!("invalid budget assumptions: {e}"))?;
        assumptions.validate()?;
        Ok(assumptions)
    }
    fn validate(&self) -> Result<(), String> {
        if self.source.trim().is_empty()
            || self.models.is_empty()
            || self.budget_usd.is_some_and(|v| !valid_cost(v))
            || self.models.iter().any(|(id, m)| {
                id.trim().is_empty()
                    || ![
                        m.per_request,
                        m.input_per_million,
                        m.output_per_million,
                        m.output_tokens,
                    ]
                    .into_iter()
                    .all(valid_cost)
                    || !m.bytes_per_token.is_finite()
                    || m.bytes_per_token <= 0.0
            })
        {
            return Err("budget assumptions require a source, models, finite nonnegative prices and a positive bytes_per_token".into());
        }
        Ok(())
    }
}
pub(crate) fn response_cost(response: &Value) -> Option<f64> {
    response
        .get("usage")?
        .get("cost")?
        .as_f64()
        .filter(|v| valid_cost(*v))
}

// Floating-point sums start at negative zero, which would appear in empty ledgers.
fn sum_usd(amounts: impl Iterator<Item = f64>) -> f64 {
    amounts.fold(0.0, std::ops::Add::add)
}

fn valid_cost(value: f64) -> bool {
    value.is_finite() && value >= 0.0
}

/// One planned request or dispatched HTTP attempt; request content is never stored.
#[derive(Clone, Debug, Serialize)]
pub struct Entry {
    /// Logical request that dispatched this attempt.
    pub context: RequestContext,
    /// Model used for this attempt.
    pub model: String,
    /// Zero-based retry index.
    pub attempt: u32,
    /// Cost calculated before dispatch.
    pub estimated_usd: f64,
    /// Provider-reported charge; absent means unknown, including transport failures.
    pub reported_usd: Option<f64>,
    /// Raw provider usage, including cache details when supplied.
    pub usage: Option<Value>,
    /// Whether an HTTP response body was received.
    pub response_received: bool,
    /// Planning only: this request belongs to a file eligible for hypothetical reuse.
    pub reuse_candidate: bool,
    /// Separate verifier available to this rule during planning.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub verifier_model: Option<String>,
}
/// Prose supplied to interpret each selected sentence.
#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SelectionContext {
    /// The selected sentence alone.
    Sentence,
    /// All eligible sentences in the same prose block.
    Paragraph,
    /// A bounded number of neighbors on either side.
    Window,
    /// All eligible prose in the document.
    Document,
}

/// Candidate counts before cache lookup and admission, without source text.
#[derive(Clone, Debug, Serialize)]
pub struct Selection {
    /// Input label and rule that selected the candidates.
    pub context: RequestContext,
    /// Candidates submitted for judgment, including cache hits.
    pub selected: usize,
    /// Unsuppressed candidates outside the configured scope.
    pub excluded: usize,
    /// Candidates removed from both selection and context.
    pub suppressed: usize,
    /// Whether a candidate filter was configured, even if all matched.
    pub filtered: bool,
    /// Evidence scope for each selected sentence.
    pub context_kind: SelectionContext,
    /// Selected sentences per enabled question, including zero matches.
    pub question_counts: BTreeMap<String, usize>,
    /// Number of neighbors per side for a glossary window.
    pub context_radius: Option<usize>,
}

/// Outstanding logical lookups for one artifact.
#[derive(Clone, Serialize)]
pub struct Outstanding {
    /// Confirmed misses before admission or retries.
    pub misses: usize,
    /// Distinct requests attributed to this artifact across the run.
    pub requests: usize,
    /// Unknown when any attributed request lacks a usable price.
    pub estimated_usd: Option<f64>,
}

/// Snapshot suitable for JSON reporting and later comparison with assumptions.
#[derive(Serialize)]
pub struct Report {
    /// Models without prices encountered while planning.
    #[serde(skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub missing_prices: std::collections::BTreeSet<String>,
    /// Misses observed during a cache-only check, grouped by artifact.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outstanding: Option<BTreeMap<String, Outstanding>>,
    /// Assumptions used for this run.
    pub assumptions: Assumptions,
    /// True when the host estimates costs without calling a model.
    pub planning: bool,
    /// Selection counts from rules that report their scope.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub selections: Vec<Selection>,
    /// Per-request or per-attempt ledger.
    pub entries: Vec<Entry>,
    /// Attributed reuse events, carrying no charges.
    pub reuse: Vec<Reuse>,
    /// Requests refused by the admission budget.
    pub budget_skipped: usize,
    /// Logical decisions served from disk, memory, or a coalesced successful request.
    pub cached_decisions: usize,
    /// Estimated avoided spend for successful reuse.
    pub cache_savings: CacheSavings,
    /// Sum of charges reported by the provider, excluding unknown charges.
    pub reported_usd: f64,
    /// Reported charges plus estimates for unreported attempts.
    pub accounted_usd: f64,
    /// Sum of pre-dispatch estimates.
    pub estimated_usd: f64,
    /// Hypothetical savings, present only in planning mode.
    pub optimization: Option<Optimization>,
}
/// Comparison of full checking with a proposed reuse strategy.
#[derive(Serialize)]
pub struct Optimization {
    /// Cost to check all selected candidates.
    pub full_estimated_usd: f64,
    /// Cost after excluding requests marked for hypothetical reuse.
    pub optimized_estimated_usd: f64,
    /// Estimated avoided cost, never a provider-reported saving.
    pub estimated_savings_usd: f64,
    /// Fraction of the full estimate avoided, expressed as a percentage.
    pub savings_percent: f64,
    /// Requests in the full plan.
    pub full_requests: usize,
    /// Requests remaining after hypothetical reuse.
    pub optimized_requests: usize,
    /// Requests excluded by hypothetical reuse.
    pub avoided_requests: usize,
}
#[derive(Default)]
struct Ledger {
    missing_prices: std::collections::BTreeSet<String>,
    outstanding: BTreeMap<String, ArtifactMisses>,
    selections: Vec<Selection>,
    entries: Vec<Entry>,
    skipped: usize,
    cache_misses: usize,
    reuse: Vec<Reuse>,
}
/// Evidence from uncached decisions, separate from the ledger of HTTP attempts.
pub enum TrialObservation {
    /// Request identity and scalar answers from one validated response.
    Decision(RequestContext, Vec<(String, f64)>),
    /// Rule ID of a request refused by the shared budget.
    BudgetSkip(String),
}

/// Provider charges observed without price assumptions or admission limits.
#[derive(Clone, Default)]
pub struct Charges(Arc<Mutex<ChargeTotals>>);

/// Unbudgeted attempts include failures and retries.
#[derive(Clone, Copy, Default)]
pub struct ChargeTotals {
    /// Attempts sent to the transport.
    pub requests: usize,
    /// Attempts with a known charge.
    pub reported: usize,
    /// Subtotal for those attempts only.
    pub reported_usd: f64,
}

impl Charges {
    /// Read totals across provider clones.
    /// # Errors
    /// Fails if a writer panicked while updating totals.
    pub fn totals(&self) -> Result<ChargeTotals, String> {
        Ok(*self.0.lock().map_err(|_| "charge lock poisoned")?)
    }

    pub(crate) fn dispatch(&self) -> Result<(), String> {
        self.0.lock().map_err(|_| "charge lock poisoned")?.requests += 1;
        Ok(())
    }

    pub(crate) fn record(&self, amount: f64) -> Result<(), String> {
        let mut totals = self.0.lock().map_err(|_| "charge lock poisoned")?;
        totals.reported += 1;
        totals.reported_usd += amount;
        Ok(())
    }
}

/// A run account shared across provider clones and file workers.
#[derive(Clone)]
pub struct Account {
    cache_only: bool,
    assumptions: Assumptions,
    planning: bool,
    reuse_candidate: bool,
    ledger: Arc<Mutex<Ledger>>,
    observations: Option<std::sync::mpsc::Sender<TrialObservation>>,
}
#[derive(Default)]
struct ArtifactMisses {
    misses: usize,
    estimates: BTreeMap<String, Option<f64>>,
}

impl Ledger {
    fn outstanding_by_artifact(&self) -> BTreeMap<String, Outstanding> {
        // Sorted artifact labels make attribution independent of lookup order.
        let mut seen = std::collections::BTreeSet::new();
        self.outstanding
            .iter()
            .map(|(artifact, misses)| {
                let mut row = Outstanding {
                    misses: misses.misses,
                    requests: 0,
                    estimated_usd: Some(0.0),
                };
                for (key, cost) in &misses.estimates {
                    if seen.insert(key) {
                        row.requests += 1;
                        row.estimated_usd = row
                            .estimated_usd
                            .zip(*cost)
                            .map(|(a, b)| a + b)
                            .filter(|v| valid_cost(*v));
                    }
                }
                (artifact.clone(), row)
            })
            .collect()
    }
}

impl Account {
    /// Create an account; planning records requests without enforcing the limit.
    /// # Errors
    /// Rejects invalid assumptions.
    pub fn new(assumptions: Assumptions, planning: bool) -> Result<Self, String> {
        assumptions.validate()?;
        Ok(Self {
            assumptions,
            cache_only: false,
            planning,
            reuse_candidate: false,
            ledger: Arc::default(),
            observations: None,
        })
    }
    /// Block provider admission even when the model costs nothing.
    #[must_use]
    pub fn cache_only(mut self) -> Self {
        self.cache_only = true;
        self
    }

    /// Whether this account forbids provider requests.
    #[must_use]
    pub fn is_cache_only(&self) -> bool {
        self.cache_only
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn outstanding(
        &self,
        key: String,
        model: &str,
        body: &Value,
        context: &RequestContext,
    ) -> Result<(), String> {
        let cost = self
            .assumptions
            .models
            .get(model)
            .map(|m| m.estimate(m.tokens(body)))
            .filter(|v| valid_cost(*v));
        let mut ledger = self.ledger.lock().map_err(|_| "accounting lock poisoned")?;
        ledger.cache_misses += 1;
        let artifact = ledger
            .outstanding
            .entry(context.artifact.clone())
            .or_default();
        artifact.misses += 1;
        artifact.estimates.insert(key, cost);
        Ok(())
    }

    /// Observe one trial on a clone that still charges the same ledger.
    #[must_use]
    pub fn trial(&self) -> (Self, std::sync::mpsc::Receiver<TrialObservation>) {
        let (sender, receiver) = std::sync::mpsc::channel();
        let mut trial = self.clone();
        trial.observations = Some(sender);
        (trial, receiver)
    }

    pub(crate) fn record_decision(
        &self,
        context: &RequestContext,
        answers: impl FnOnce() -> Vec<(String, f64)>,
    ) {
        self.observe(|| TrialObservation::Decision(context.clone(), answers()));
    }

    pub(crate) fn record_selection(&self, selection: Selection) -> Result<(), String> {
        self.ledger
            .lock()
            .map_err(|_| "accounting lock poisoned")?
            .selections
            .push(selection);
        Ok(())
    }

    fn observe(&self, event: impl FnOnce() -> TrialObservation) {
        if let Some(sender) = &self.observations {
            let _ = sender.send(event());
        }
    }

    /// Clone this account with requests marked as hypothetical reuse candidates.
    /// The ledger stays shared. This does not enable caching or skip live requests.
    /// # Errors
    /// Rejects execution accounts to keep hypothetical savings out of actual spend.
    pub fn with_reuse_candidate(mut self) -> Result<Self, String> {
        if !self.planning {
            return Err("reuse estimates require planning mode".into());
        }
        self.reuse_candidate = true;
        Ok(self)
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn shares_ledger(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.ledger, &other.ledger)
            && self.planning == other.planning
            && self.cache_only == other.cache_only
    }
    pub(crate) fn planning(&self) -> bool {
        self.planning
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn cache_miss(&self) -> Result<(), String> {
        self.ledger
            .lock()
            .map_err(|_| "accounting lock poisoned")?
            .cache_misses += 1;
        Ok(())
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn cache_hit(
        &self,
        context: &RequestContext,
        origin: Option<RequestContext>,
        estimated_savings_usd: Option<f64>,
    ) -> Result<(), String> {
        self.ledger
            .lock()
            .map_err(|_| "accounting lock poisoned")?
            .reuse
            .push(Reuse {
                context: context.clone(),
                origin,
                estimated_savings_usd,
            });
        Ok(())
    }
    pub(crate) fn check_model(&self, model: &str) -> Result<(), String> {
        if self.assumptions.models.contains_key(model) {
            return Ok(());
        }
        if self.planning {
            self.ledger
                .lock()
                .map_err(|_| "accounting lock poisoned")?
                .missing_prices
                .insert(model.into());
        }
        Err(format!("no budget assumptions for model {model}"))
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn check_generation(&self, model: &str, max_tokens: u32) -> Result<(), String> {
        if self.cache_only {
            return Ok(());
        }
        self.check_model(model)?;
        if self.assumptions.budget_usd.is_none()
            || self.assumptions.models[model].output_tokens < f64::from(max_tokens)
        {
            return Err(
                "generation requires an explicit run budget and output_tokens at least max_tokens"
                    .into(),
            );
        }
        Ok(())
    }

    pub(crate) fn plan_decision(
        &self,
        model: &str,
        body: &Value,
        context: &RequestContext,
        verifier: Option<&str>,
    ) -> Result<(), String> {
        let id = self.reserve(model, body, 0, context)?;
        if let Some(verifier) = verifier {
            self.ledger
                .lock()
                .map_err(|_| "accounting lock poisoned")?
                .entries[id]
                .verifier_model = Some(verifier.into());
            self.check_model(verifier)?;
        }
        Ok(())
    }

    pub(crate) fn reserve(
        &self,
        model: &str,
        body: &Value,
        attempt: u32,
        context: &RequestContext,
    ) -> Result<usize, String> {
        self.check_model(model)?;
        let m = &self.assumptions.models[model];
        self.reserve_units(model, m.tokens(body), attempt, context)
    }

    pub(crate) fn reserve_units(
        &self,
        model: &str,
        tokens: f64,
        attempt: u32,
        context: &RequestContext,
    ) -> Result<usize, String> {
        self.check_model(model)?;
        let m = &self.assumptions.models[model];
        if self.cache_only {
            return Err("provider work unavailable in cache-only mode".into());
        }
        let estimated = m.estimate(tokens);
        let mut ledger = self.ledger.lock().map_err(|_| "accounting lock poisoned")?;
        let spent: f64 = ledger
            .entries
            .iter()
            .map(|e| e.reported_usd.unwrap_or(e.estimated_usd))
            .sum();
        if !valid_cost(estimated) || !(spent + estimated).is_finite() {
            return Err("budget estimate overflow".into());
        }
        if !self.planning
            && self
                .assumptions
                .budget_usd
                .is_some_and(|limit| spent + estimated > limit)
        {
            ledger.skipped += 1;
            self.observe(|| TrialObservation::BudgetSkip(context.rule_id.clone()));
            return Err("budget exhausted; remote coverage incomplete".into());
        }
        let id = ledger.entries.len();
        // Unsettled reservations remain charged at their estimate, even on cancellation.
        ledger.entries.push(Entry {
            context: context.clone(),
            model: model.into(),
            attempt,
            estimated_usd: estimated,
            reported_usd: None,
            usage: None,
            response_received: false,
            reuse_candidate: self.reuse_candidate,
            verifier_model: None,
        });
        Ok(id)
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn reported_cost(&self, request_id: u64) -> Result<Option<f64>, String> {
        let ledger = self.ledger.lock().map_err(|_| "accounting lock poisoned")?;
        let mut attempts = ledger
            .entries
            .iter()
            .rev()
            .filter(|entry| entry.context.request_id == request_id);
        let Some(last) = attempts.next() else {
            return Ok(None);
        };
        let mut cost = last.reported_usd;
        let mut attempt = last.attempt;
        while attempt > 0 {
            let Some(previous) = attempts.next() else {
                return Ok(None);
            };
            cost = cost.zip(previous.reported_usd).map(|(a, b)| a + b);
            attempt = previous.attempt;
        }
        Ok(cost)
    }

    pub(crate) fn settle(&self, id: usize, response: Option<&Value>) -> Result<f64, String> {
        let mut ledger = self.ledger.lock().map_err(|_| "accounting lock poisoned")?;
        let entry = &mut ledger.entries[id];
        entry.response_received = true;
        entry.usage = response.and_then(|v| v.get("usage")).cloned();
        entry.reported_usd = response.and_then(response_cost);
        Ok(entry.reported_usd.unwrap_or(entry.estimated_usd))
    }
    /// Mark a round boundary without copying entries from earlier rounds.
    /// # Errors
    /// Reports a poisoned accounting lock.
    pub fn entry_count(&self) -> Result<usize, String> {
        Ok(self
            .ledger
            .lock()
            .map_err(|_| "accounting lock poisoned")?
            .entries
            .len())
    }

    /// Copy the current ledger without changing historical estimates.
    /// # Errors
    /// Reports a poisoned accounting lock.
    pub fn report(&self) -> Result<Report, String> {
        let ledger = self.ledger.lock().map_err(|_| "accounting lock poisoned")?;
        let mut cache_savings = CacheSavings {
            misses: ledger.cache_misses,
            ..CacheSavings::default()
        };
        for hit in &ledger.reuse {
            cache_savings.record(hit.estimated_savings_usd);
        }
        let estimated_usd = sum_usd(ledger.entries.iter().map(|e| e.estimated_usd));
        let accounted_usd = sum_usd(
            ledger
                .entries
                .iter()
                .map(|e| e.reported_usd.unwrap_or(e.estimated_usd)),
        );
        Ok(Report {
            missing_prices: ledger.missing_prices.clone(),
            outstanding: self.cache_only.then(|| ledger.outstanding_by_artifact()),
            cache_savings: cache_savings.summary(Some(accounted_usd)),
            assumptions: self.assumptions.clone(),
            planning: self.planning,
            reported_usd: sum_usd(ledger.entries.iter().filter_map(|e| e.reported_usd)),
            accounted_usd,
            estimated_usd,
            selections: ledger.selections.clone(),
            entries: ledger.entries.clone(),
            budget_skipped: ledger.skipped,
            cached_decisions: ledger.reuse.len(),
            reuse: ledger.reuse.clone(),
            optimization: self.planning.then(|| {
                let saved = sum_usd(
                    ledger
                        .entries
                        .iter()
                        .filter(|e| e.reuse_candidate)
                        .map(|e| e.estimated_usd),
                );
                let remaining = sum_usd(
                    ledger
                        .entries
                        .iter()
                        .filter(|e| !e.reuse_candidate)
                        .map(|e| e.estimated_usd),
                );
                let avoided = ledger.entries.iter().filter(|e| e.reuse_candidate).count();
                Optimization {
                    full_estimated_usd: estimated_usd,
                    optimized_estimated_usd: remaining,
                    estimated_savings_usd: saved,
                    savings_percent: if estimated_usd > 0.0 {
                        saved / estimated_usd * 100.0
                    } else {
                        0.0
                    },
                    full_requests: ledger.entries.len(),
                    optimized_requests: ledger.entries.len() - avoided,
                    avoided_requests: avoided,
                }
            }),
        })
    }
}
