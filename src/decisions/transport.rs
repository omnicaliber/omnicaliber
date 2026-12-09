//! Host-owned HTTP transport for decision requests. Credentials stay with the host.
use std::{future::Future, pin::Pin};

/// One HTTP response, before Rust validates its decision answers.
pub struct DecisionResponse {
    /// HTTP status code.
    pub status: u16,
    /// Retry-After header, if supplied.
    pub retry_after: Option<String>,
    /// Response bytes. Missing when reading the body failed.
    pub body: ResponseBody,
}

/// Pending response body on a native host. Headers are available before this resolves.
#[cfg(not(target_arch = "wasm32"))]
pub type ResponseBody = Pin<Box<dyn Future<Output = Option<Vec<u8>>> + Send>>;
/// Pending response body on the browser executor.
#[cfg(target_arch = "wasm32")]
pub type ResponseBody = Pin<Box<dyn Future<Output = Option<Vec<u8>>>>>;

/// Pending transport operation on a native host.
#[cfg(not(target_arch = "wasm32"))]
pub type TransportFuture<'a> =
    Pin<Box<dyn Future<Output = Result<DecisionResponse, String>> + Send + 'a>>;
/// Pending transport operation on the browser's single-threaded executor.
#[cfg(target_arch = "wasm32")]
pub type TransportFuture<'a> = Pin<Box<dyn Future<Output = Result<DecisionResponse, String>> + 'a>>;

/// Transport supplied by a composition root. Implementations must not expose
/// credentials or response bodies in errors, and must reject redirects.
pub trait DecisionTransport: Send + Sync {
    /// Send one attempt. Rust owns retries, budgets, and answer validation.
    fn post(&self, body: serde_json::Value) -> TransportFuture<'_>;
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) struct HttpTransport {
    pub client: reqwest::Client,
    pub endpoint: String,
}

#[cfg(not(target_arch = "wasm32"))]
impl DecisionTransport for HttpTransport {
    fn post(&self, body: serde_json::Value) -> TransportFuture<'_> {
        Box::pin(async move {
            let response = self
                .client
                .post(&self.endpoint)
                .json(&body)
                .send()
                .await
                .map_err(|_| "OpenRouter transport failure".to_owned())?;
            let status = response.status().as_u16();
            let retry_after = response
                .headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|value| value.to_str().ok())
                .map(str::to_owned);
            let body =
                Box::pin(async move { response.bytes().await.ok().map(|bytes| bytes.to_vec()) });
            Ok(DecisionResponse {
                status,
                retry_after,
                body,
            })
        })
    }
}
