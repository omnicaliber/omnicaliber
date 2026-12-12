//! GitHub issue references accepted in TODO comments.
use std::fmt;

/// A GitHub issue or pull request named by repository and number.
///
/// Owner and repository names compare case-insensitively, as GitHub resolves them.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct IssueReference {
    owner: String,
    repo: String,
    number: u64,
}

impl PartialEq for IssueReference {
    fn eq(&self, other: &Self) -> bool {
        self.number == other.number
            && self.owner.eq_ignore_ascii_case(&other.owner)
            && self.repo.eq_ignore_ascii_case(&other.repo)
    }
}

impl Eq for IssueReference {}

impl std::hash::Hash for IssueReference {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.key().hash(state);
    }
}

/// Why text that looks like an issue reference cannot name a GitHub issue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReferenceError {
    /// The owner is not a valid GitHub user or organization name.
    InvalidOwner(String),
    /// The repository name is not a valid GitHub repository name.
    InvalidRepository(String),
    /// The issue number is missing, zero, or out of range.
    InvalidNumber(String),
    /// The text is not `owner/repo#123` or a GitHub issue or pull request URL.
    Unrecognized(String),
}

impl fmt::Display for ReferenceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidOwner(owner) => write!(f, "`{owner}` is not a valid GitHub owner"),
            Self::InvalidRepository(repo) => {
                write!(f, "`{repo}` is not a valid GitHub repository name")
            }
            Self::InvalidNumber(number) => {
                write!(f, "`{number}` is not a valid issue number")
            }
            Self::Unrecognized(text) => write!(
                f,
                "`{text}` is neither `owner/repo#123` nor a GitHub issue or pull request URL"
            ),
        }
    }
}

impl std::error::Error for ReferenceError {}

impl IssueReference {
    /// Validate a reference from its parts.
    ///
    /// # Errors
    /// Rejects names GitHub would not accept and a zero issue number.
    pub fn new(owner: &str, repo: &str, number: u64) -> Result<Self, ReferenceError> {
        if !valid_owner(owner) {
            return Err(ReferenceError::InvalidOwner(owner.to_owned()));
        }
        if !valid_repo(repo) {
            return Err(ReferenceError::InvalidRepository(repo.to_owned()));
        }
        if number == 0 {
            return Err(ReferenceError::InvalidNumber(number.to_string()));
        }
        Ok(Self {
            owner: owner.to_owned(),
            repo: repo.to_owned(),
            number,
        })
    }

    /// Parse `owner/repo#123`.
    ///
    /// # Errors
    /// Reports which part of the shorthand is malformed.
    pub fn parse_shorthand(text: &str) -> Result<Self, ReferenceError> {
        let unrecognized = || ReferenceError::Unrecognized(text.to_owned());
        let (path, number) = text.split_once('#').ok_or_else(unrecognized)?;
        let (owner, repo) = path.split_once('/').ok_or_else(unrecognized)?;
        Self::new(owner, repo, parse_number(number)?)
    }

    /// Parse `https://github.com/owner/repo/issues/123` or `.../pull/123`.
    /// The scheme and `www.` are optional. Later path segments such as
    /// `/files`, a query, and a fragment are ignored.
    ///
    /// # Errors
    /// Rejects other hosts and paths, and reports malformed parts.
    pub fn parse_url(text: &str) -> Result<Self, ReferenceError> {
        let unrecognized = || ReferenceError::Unrecognized(text.to_owned());
        let host = text
            .strip_prefix("https://")
            .or_else(|| text.strip_prefix("http://"))
            .unwrap_or(text);
        let rest = host
            .strip_prefix("github.com/")
            .or_else(|| host.strip_prefix("www.github.com/"))
            .ok_or_else(unrecognized)?;
        let path = rest.split(['#', '?']).next().unwrap_or_default();
        let mut parts = path.split('/');
        let (Some(owner), Some(repo), Some(kind), Some(number)) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return Err(unrecognized());
        };
        if !matches!(kind, "issues" | "pull") {
            return Err(unrecognized());
        }
        Self::new(owner, repo, parse_number(number)?)
    }

    /// Repository owner, as written.
    #[must_use]
    pub fn owner(&self) -> &str {
        &self.owner
    }

    /// Repository name, as written.
    #[must_use]
    pub fn repo(&self) -> &str {
        &self.repo
    }

    /// Issue or pull request number.
    #[must_use]
    pub fn number(&self) -> u64 {
        self.number
    }

    /// Case-insensitive identity used for caching and deduplication.
    #[must_use]
    pub fn key(&self) -> String {
        format!(
            "{}/{}#{}",
            self.owner.to_ascii_lowercase(),
            self.repo.to_ascii_lowercase(),
            self.number
        )
    }

    pub(super) fn api_url(&self) -> String {
        format!(
            "{}/repos/{}/{}/issues/{}",
            super::GITHUB_API,
            self.owner,
            self.repo,
            self.number
        )
    }
}

impl fmt::Display for IssueReference {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}#{}", self.owner, self.repo, self.number)
    }
}

fn parse_number(text: &str) -> Result<u64, ReferenceError> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(ReferenceError::InvalidNumber(text.to_owned()));
    }
    text.parse()
        .map_err(|_| ReferenceError::InvalidNumber(text.to_owned()))
}

/// GitHub logins: 1–39 ASCII alphanumerics or single inner hyphens.
fn valid_owner(owner: &str) -> bool {
    (1..=39).contains(&owner.len())
        && owner
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        && !owner.starts_with('-')
        && !owner.ends_with('-')
        && !owner.contains("--")
}

/// GitHub repository names: 1–100 ASCII alphanumerics, `.`, `-`, or `_`,
/// excluding the path segments `.` and `..`.
fn valid_repo(repo: &str) -> bool {
    (1..=100).contains(&repo.len())
        && repo
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_'))
        && repo != "."
        && repo != ".."
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "test fixtures")]
mod tests {
    use super::*;

    #[test]
    fn parses_shorthand_and_urls_to_the_same_identity() {
        let shorthand = IssueReference::parse_shorthand("vitejs/vite#12345").unwrap();
        for url in [
            "https://github.com/vitejs/vite/issues/12345",
            "https://github.com/ViteJS/Vite/issues/12345/",
            "https://github.com/vitejs/vite/pull/12345#issuecomment-1",
            "https://www.github.com/vitejs/vite/issues/12345?q=1",
            "https://github.com/vitejs/vite/pull/12345/files",
            "github.com/vitejs/vite/issues/12345",
        ] {
            let parsed = IssueReference::parse_url(url).unwrap();
            assert_eq!(parsed, shorthand, "{url}");
            assert_eq!(parsed.key(), shorthand.key());
        }
        let mixed = IssueReference::parse_shorthand("ViteJS/Vite#12345").unwrap();
        assert_eq!(mixed, shorthand);
        assert_eq!(
            std::collections::HashSet::from([mixed, shorthand.clone()]).len(),
            1
        );
        assert_ne!(
            IssueReference::parse_shorthand("vitejs/vite#1").unwrap(),
            shorthand
        );
        assert_eq!(shorthand.to_string(), "vitejs/vite#12345");
        assert_eq!(
            shorthand.api_url(),
            "https://api.github.com/repos/vitejs/vite/issues/12345"
        );
        assert_eq!(
            IssueReference::parse_shorthand("rust-lang/rust.vim#4")
                .unwrap()
                .repo(),
            "rust.vim"
        );
    }

    #[test]
    fn rejects_malformed_parts() {
        for (text, expected) in [
            ("-bad/repo#1", ReferenceError::InvalidOwner("-bad".into())),
            ("a--b/repo#1", ReferenceError::InvalidOwner("a--b".into())),
            ("owner/..#1", ReferenceError::InvalidRepository("..".into())),
            (
                "owner/re po#1",
                ReferenceError::InvalidRepository("re po".into()),
            ),
            ("owner/repo#0", ReferenceError::InvalidNumber("0".into())),
            ("owner/repo#", ReferenceError::InvalidNumber(String::new())),
            (
                "owner/repo#12a",
                ReferenceError::InvalidNumber("12a".into()),
            ),
            ("owner/repo#+1", ReferenceError::InvalidNumber("+1".into())),
            (
                "owner/repo#99999999999999999999999",
                ReferenceError::InvalidNumber("99999999999999999999999".into()),
            ),
            ("repo#1", ReferenceError::Unrecognized("repo#1".into())),
        ] {
            assert_eq!(
                IssueReference::parse_shorthand(text),
                Err(expected),
                "{text}"
            );
        }
        for url in [
            "https://gitlab.com/owner/repo/issues/1",
            "https://github.com/owner/repo/discussions/1",
            "https://github.com/owner/repo/issues",
            "https://github.com.evil.example/owner/repo/issues/1",
        ] {
            assert!(
                matches!(
                    IssueReference::parse_url(url),
                    Err(ReferenceError::Unrecognized(_))
                ),
                "{url}"
            );
        }
    }
}
