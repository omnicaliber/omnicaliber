//! The native GitHub REST transport.
use super::{GITHUB_API, IssueResponse, IssueTransport, IssueTransportFuture};

/// Sends issue requests to the GitHub REST API with `reqwest`, optionally
/// authenticated with a token. Redirects are returned to the service, not followed.
pub struct GitHubTransport {
    client: reqwest::Client,
    token: Option<String>,
}

impl GitHubTransport {
    /// Build a transport. An empty token is treated as absent.
    ///
    /// # Errors
    /// Fails if the underlying `reqwest` client cannot be constructed.
    pub fn new(token: Option<String>) -> Result<Self, String> {
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(concat!("omnicaliber/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|_| "could not create the GitHub HTTP client".to_owned())?;
        Ok(Self {
            client,
            token: token.filter(|token| !token.trim().is_empty()),
        })
    }

    /// Build a transport authenticated with `GITHUB_TOKEN` when it is set.
    /// Unauthenticated requests share GitHub's lower per-address rate limit.
    ///
    /// # Errors
    /// Fails if the underlying `reqwest` client cannot be constructed.
    pub fn from_env() -> Result<Self, String> {
        Self::new(std::env::var("GITHUB_TOKEN").ok())
    }
}

impl IssueTransport for GitHubTransport {
    fn get<'a>(&'a self, url: &'a str, etag: Option<&'a str>) -> IssueTransportFuture<'a> {
        Box::pin(async move {
            if !url.starts_with(&format!("{GITHUB_API}/")) {
                return Err("refusing a request outside the GitHub API".to_owned());
            }
            let mut request = self
                .client
                .get(url)
                .header(reqwest::header::ACCEPT, "application/vnd.github+json")
                .header("X-GitHub-Api-Version", "2022-11-28");
            if let Some(token) = &self.token {
                request = request.bearer_auth(token);
            }
            if let Some(etag) = etag {
                request = request.header(reqwest::header::IF_NONE_MATCH, etag);
            }
            let response = request.send().await.map_err(|error| reason(&error))?;
            let header = |name: &str| {
                response
                    .headers()
                    .get(name)
                    .and_then(|value| value.to_str().ok())
                    .map(str::to_owned)
            };
            let mut issue = IssueResponse {
                status: response.status().as_u16(),
                etag: header("etag"),
                retry_after: header("retry-after"),
                rate_limit_remaining: header("x-ratelimit-remaining"),
                rate_limit_reset: header("x-ratelimit-reset"),
                location: header("location"),
                body: Vec::new(),
            };
            let mut response = response;
            while let Some(chunk) = response.chunk().await.map_err(|error| reason(&error))? {
                if issue.body.len() + chunk.len() > MAX_BODY_BYTES {
                    return Err("the GitHub response exceeded 1 MiB".to_owned());
                }
                issue.body.extend_from_slice(&chunk);
            }
            Ok(issue)
        })
    }

    fn authenticated(&self) -> bool {
        self.token.is_some()
    }
}

/// Issue JSON is a few kilobytes even with a long description.
const MAX_BODY_BYTES: usize = 1 << 20;

/// A category without the request URL or headers, which could carry the token.
fn reason(error: &reqwest::Error) -> String {
    if error.is_timeout() {
        "request timed out"
    } else if error.is_connect() {
        "could not connect to GitHub"
    } else if error.is_body() || error.is_decode() {
        "could not read the GitHub response"
    } else {
        "request to GitHub failed"
    }
    .to_owned()
}
