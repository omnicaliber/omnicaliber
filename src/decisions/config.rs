//! Selection of hosted or local decision servers.
#[cfg(not(target_arch = "wasm32"))]
use super::OpenRouter;
use super::OpenRouterConfig;
use serde::Deserialize;

/// The API served by the configured endpoint.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Provider {
    /// Hosted Jev with an `OpenRouter` API key.
    #[default]
    Openrouter,
    /// An unauthenticated, text-only System One server, such as Ollama or Kev.
    SystemOne,
    /// Dedicated text and image detection tasks.
    Pangram,
}

/// Endpoint selection and request limits for the primary decision provider.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProviderConfig {
    /// Selects wire format, authentication, and input capabilities.
    #[serde(default)]
    pub provider: Provider,
    /// Full request URL. Required for System One.
    pub endpoint: Option<String>,
    /// Model identifier and shared request limits.
    #[serde(flatten)]
    pub settings: OpenRouterConfig,
}

impl ProviderConfig {
    /// Environment variable for the selected provider, if it uses a key.
    #[must_use]
    pub const fn credential_variable(&self) -> Option<&'static str> {
        match self.provider {
            Provider::Openrouter => Some("OPENROUTER_API_KEY"),
            Provider::Pangram => Some("PANGRAM_API_KEY"),
            Provider::SystemOne => None,
        }
    }

    /// Construct a native client. System One never sends the supplied key.
    /// # Errors
    /// Rejects missing endpoints, credentials, or invalid client settings.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn build(self, key: &str) -> Result<OpenRouter, String> {
        match self.provider {
            Provider::Pangram => {
                if self.endpoint.is_some() {
                    return Err("Pangram uses fixed endpoints".into());
                }
                super::pangram::client(key, self.settings)
            }
            Provider::Openrouter => OpenRouter::with_endpoint(
                key,
                self.settings,
                self.endpoint
                    .as_deref()
                    .unwrap_or("https://openrouter.ai/api/alpha/decisions"),
            ),
            Provider::SystemOne => OpenRouter::with_endpoint_dialect(
                "",
                self.settings,
                self.endpoint
                    .as_deref()
                    .ok_or("System One requires a decisions.endpoint")?,
                super::Dialect::SystemOne,
            ),
        }
    }
}
