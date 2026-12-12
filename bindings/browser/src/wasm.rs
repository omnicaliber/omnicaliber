//! JavaScript bridge. The callback owns credentials, fetch, and `AbortController`.
use super::{lint_config, lint_local_json, lint_remote_prepared, prepare};
use core::cell::RefCell;
use omnicaliber_core::config::Config;
use omnicaliber_core::{
    accounting::{Account, Assumptions},
    cancellation::Cancellation,
    decisions::{
        OpenRouter,
        transport::{DecisionResponse, DecisionTransport, TransportFuture},
    },
    issue_state::{
        IssueCacheStorage, IssueResponse, IssueStates, IssueTransport, IssueTransportFuture,
    },
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
};
use wasm_bindgen::prelude::*;

thread_local! {
    static CALLBACKS: RefCell<BTreeMap<u32, js_sys::Function>> = const { RefCell::new(BTreeMap::new()) };
    static ISSUE_CALLBACK: RefCell<Option<js_sys::Function>> = const { RefCell::new(None) };
    /// Issue states for the page session: observations are reused until the
    /// page reloads, and the rate limit is shared by every run.
    static ISSUES: Arc<IssueStates> = Arc::new(IssueStates::new(
        Arc::new(PageIssueTransport),
        IssueCacheStorage::Memory,
    ));
}
static NEXT: AtomicU32 = AtomicU32::new(1);
#[derive(Deserialize)]
struct ResponseHead {
    status: u16,
    retry_after: Option<String>,
}
fn to_js(value: &impl Serialize) -> Result<JsValue, String> {
    value
        .serialize(&serde_wasm_bindgen::Serializer::json_compatible())
        .map_err(|_| "could not serialize browser result".into())
}
struct BrowserTransport(u32);
impl Drop for BrowserTransport {
    fn drop(&mut self) {
        CALLBACKS.with(|callbacks| callbacks.borrow_mut().remove(&self.0));
    }
}
// Dropping a Rust deadline/cancellation future must also stop the host request.
struct RequestGuard(js_sys::Function);
impl Drop for RequestGuard {
    fn drop(&mut self) {
        let _ = self.0.call0(&JsValue::NULL);
    }
}
fn property(value: &JsValue, name: &str) -> Result<JsValue, &'static str> {
    js_sys::Reflect::get(value, &JsValue::from_str(name)).map_err(|_| "invalid browser response")
}
fn function(value: &JsValue, name: &str) -> Result<js_sys::Function, &'static str> {
    property(value, name)?
        .dyn_into()
        .map_err(|_| "invalid browser callback")
}
impl DecisionTransport for BrowserTransport {
    fn post(&self, body: serde_json::Value) -> TransportFuture<'_> {
        Box::pin(async move {
            let callback = CALLBACKS
                .with(|callbacks| callbacks.borrow().get(&self.0).cloned())
                .ok_or("browser transport is unavailable")?;
            let request = callback
                .call1(&JsValue::NULL, &to_js(&body)?)
                .map_err(|_| "browser request failed")?;
            let guard = RequestGuard(function(&request, "cancel")?);
            let promise = property(&request, "response")?
                .dyn_into::<js_sys::Promise>()
                .map_err(|_| "browser transport must return a response promise")?;
            let response = wasm_bindgen_futures::JsFuture::from(promise)
                .await
                .map_err(|_| "browser request failed")?;
            let head: ResponseHead = serde_wasm_bindgen::from_value(property(&response, "head")?)
                .map_err(|_| "invalid browser response headers")?;
            let body = function(&response, "body")?;
            Ok(DecisionResponse {
                status: head.status,
                retry_after: head.retry_after,
                body: Box::pin(async move {
                    let _guard = guard;
                    let promise = body
                        .call0(&JsValue::NULL)
                        .ok()?
                        .dyn_into::<js_sys::Promise>()
                        .ok()?;
                    wasm_bindgen_futures::JsFuture::from(promise)
                        .await
                        .ok()?
                        .as_string()
                        .map(String::into_bytes)
                }),
            })
        })
    }
}

/// The page's GitHub transport. It sends no credentials, so
/// [`IssueTransport::authenticated`] keeps its default.
struct PageIssueTransport;

/// What the page's issue callback resolves to: the response's status, the
/// headers the issue-state service reads, and the body text.
#[derive(Deserialize)]
struct PageIssueResponse {
    status: u16,
    etag: Option<String>,
    retry_after: Option<String>,
    rate_limit_remaining: Option<String>,
    rate_limit_reset: Option<String>,
    location: Option<String>,
    body: String,
}

impl IssueTransport for PageIssueTransport {
    fn get<'a>(&'a self, url: &'a str, etag: Option<&'a str>) -> IssueTransportFuture<'a> {
        Box::pin(async move {
            // The native transport enforces the same boundary; the page's
            // callback only ever sees GitHub API URLs.
            if !url.starts_with(&format!("{}/", omnicaliber_core::issue_state::GITHUB_API)) {
                return Err(format!("refusing a non-GitHub issue URL: {url}"));
            }
            let callback = ISSUE_CALLBACK
                .with(|callback| callback.borrow().clone())
                .ok_or("the page supplied no issue transport")?;
            let promise = callback
                .call2(
                    &JsValue::NULL,
                    &JsValue::from_str(url),
                    &etag.map_or(JsValue::NULL, JsValue::from_str),
                )
                .map_err(|_| "issue request failed")?
                .dyn_into::<js_sys::Promise>()
                .map_err(|_| "issue transport must return a promise")?;
            let response = wasm_bindgen_futures::JsFuture::from(promise)
                .await
                .map_err(|_| "issue request failed")?;
            let response: PageIssueResponse =
                serde_wasm_bindgen::from_value(response).map_err(|_| "invalid issue response")?;
            if response.body.len() > 1 << 20 {
                return Err("the GitHub response exceeded 1 MiB".to_owned());
            }
            Ok(IssueResponse {
                status: response.status,
                etag: response.etag,
                retry_after: response.retry_after,
                rate_limit_remaining: response.rate_limit_remaining,
                rate_limit_reset: response.rate_limit_reset,
                location: response.location,
                body: response.body.into_bytes(),
            })
        })
    }
}

/// Supply the page's GitHub transport for issue lookups. The callback receives
/// an `https://api.github.com` URL and an optional `ETag`, sends one `GET`
/// without following redirects, and resolves to `{status, etag, retry_after,
/// rate_limit_remaining, rate_limit_reset, location, body}`; it rejects when no
/// status was received.
#[wasm_bindgen(js_name = setIssueTransport)]
pub fn set_issue_transport(callback: js_sys::Function) {
    ISSUE_CALLBACK.with(|current| *current.borrow_mut() = Some(callback));
}

/// The session issue service, once the page supplied a transport.
fn session_issues() -> Option<Arc<IssueStates>> {
    ISSUE_CALLBACK
        .with(|callback| callback.borrow().is_some())
        .then(|| ISSUES.with(Arc::clone))
}

/// Run deterministic checks and await linked-source rules that look up
/// issues through the page's transport.
/// # Errors
/// Returns configuration and input errors.
#[wasm_bindgen(js_name = lintAsync)]
pub async fn lint_async(
    source: String,
    config: JsValue,
    options: JsValue,
) -> Result<JsValue, JsValue> {
    let run = async {
        let config: Config =
            serde_wasm_bindgen::from_value(config).map_err(|_| "invalid configuration")?;
        let issues = session_issues();
        let result = lint_local_json(
            &source,
            config,
            &run_options(options)?,
            issues.as_deref(),
            &Cancellation::default(),
        )
        .await?;
        to_js(&result)
    };
    run.await.map_err(|error: String| JsValue::from_str(&error))
}

/// Run only deterministic checks. This entry point cannot call JavaScript fetch.
/// # Errors
/// Returns configuration and input errors without including credentials.
#[wasm_bindgen]
pub fn lint(source: &str, config: JsValue, options: JsValue) -> Result<JsValue, JsValue> {
    let config: Config = serde_wasm_bindgen::from_value(config)
        .map_err(|_| JsValue::from_str("invalid configuration"))?;
    lint_config(
        source,
        config,
        &run_options(options).map_err(|error| JsValue::from_str(&error))?,
    )
    .and_then(|result| to_js(&result))
    .map_err(|error| JsValue::from_str(&error))
}

/// Cancellation shared with the Rust decision runner.
#[wasm_bindgen]
pub struct BrowserRun(Cancellation);
#[wasm_bindgen]
impl BrowserRun {
    /// Start an uncancelled run.
    #[must_use]
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        Self(Cancellation::default())
    }
    /// Cancel outstanding decisions and their host request handles.
    pub fn cancel(&self) {
        self.0.cancel();
    }
    /// Execute or plan paid checks with caller-supplied budget assumptions.
    /// The callback returns `{cancel, response}`. The response promise resolves to
    /// `{head, body}`: status/retry headers and a function returning a body promise.
    /// The cancel callback must abort the request, including any pending body read.
    /// # Errors
    /// Reports configuration errors; provider failures remain in the result.
    pub async fn execute(
        &self,
        source: String,
        config: JsValue,
        assumptions: JsValue,
        planning: bool,
        callback: js_sys::Function,
        options: JsValue,
    ) -> Result<JsValue, JsValue> {
        self.execute_inner(source, config, assumptions, planning, callback, options)
            .await
            .map_err(|error| JsValue::from_str(&error))
    }
}
impl Default for BrowserRun {
    fn default() -> Self {
        Self::new()
    }
}
impl BrowserRun {
    async fn execute_inner(
        &self,
        source: String,
        config: JsValue,
        assumptions: JsValue,
        planning: bool,
        callback: js_sys::Function,
        options: JsValue,
    ) -> Result<JsValue, String> {
        let config: Config =
            serde_wasm_bindgen::from_value(config).map_err(|_| "invalid configuration")?;
        let assumptions: Assumptions = serde_wasm_bindgen::from_value(assumptions)
            .map_err(|_| "invalid budget assumptions")?;
        let (parsed, rules, policy) = prepare(&source, config)?;
        let account = Account::new(assumptions, planning)?;
        if parsed.decisions.provider != omnicaliber_core::decisions::Provider::Openrouter
            || parsed.decisions.endpoint.is_some()
        {
            return Err("browser transport supports only the default OpenRouter endpoint".into());
        }
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        CALLBACKS.with(|callbacks| callbacks.borrow_mut().insert(id, callback));
        let transport = Arc::new(BrowserTransport(id));
        let provider = OpenRouter::with_transport(
            parsed.decisions.settings.clone(),
            transport,
            "browser-session",
        )?
        .with_account(account.clone())?
        .with_cancellation(self.0.clone());
        let issues = session_issues();
        let mut result = lint_remote_prepared(
            &source,
            &parsed,
            &rules,
            &policy,
            &provider,
            issues.as_deref(),
            &self.0,
            &run_options(options)?,
        )
        .await?;
        result["accounting"] =
            serde_json::to_value(account.report()?).map_err(|_| "could not serialize usage")?;
        to_js(&result)
    }
}

/// Run deterministic structured checks on the original source spelling.
/// # Errors
/// Returns unsupported policies, invalid input, and serialization errors.
#[wasm_bindgen]
pub async fn lint_records(
    source: &str,
    format: &str,
    config: &str,
    options: JsValue,
) -> Result<JsValue, JsValue> {
    super::lint_records_json(
        source,
        format,
        config,
        &run_options(options).map_err(|error| JsValue::from_str(&error))?,
    )
    .await
    .and_then(|result| to_js(&result))
    .map_err(|error| JsValue::from_str(&error))
}

/// Check extracted text without interpreting Markdown or suppression comments.
/// # Errors
/// Returns input and serialization errors.
#[wasm_bindgen]
pub fn lint_extracted(source: &str, config: &str, options: JsValue) -> Result<JsValue, JsValue> {
    super::lint_extracted_json(
        source,
        config,
        &run_options(options).map_err(|error| JsValue::from_str(&error))?,
    )
    .and_then(|result| to_js(&result))
    .map_err(|error| JsValue::from_str(&error))
}

fn run_options(value: JsValue) -> Result<super::RunOptions, String> {
    if value.is_null() || value.is_undefined() {
        return Ok(super::RunOptions::default());
    }
    serde_wasm_bindgen::from_value(value).map_err(|_| "invalid run options".into())
}

/// List metadata and option schemas without provider access.
///
/// # Errors
/// Reports invalid host composition or serialization failure.
#[wasm_bindgen(js_name = listRules)]
pub fn list_rules() -> Result<JsValue, JsValue> {
    let catalog = super::rule_catalog_json().map_err(|error| JsValue::from_str(&error))?;
    to_js(&catalog).map_err(|error| JsValue::from_str(&error))
}

/// Validate rule options against the catalog schema and typed configuration.
/// # Errors
/// Returns the rule's configuration error without evaluating any content.
#[wasm_bindgen(js_name = validateRuleOptions)]
pub fn validate_rule_options(id: &str, options: &str) -> Result<(), JsValue> {
    let validate = || -> Result<(), String> {
        let options = serde_json::from_str(options).map_err(|error| error.to_string())?;
        super::rule_registry()?.validate(id, options)?;
        Ok(())
    };
    validate().map_err(|error| JsValue::from_str(&error))
}
