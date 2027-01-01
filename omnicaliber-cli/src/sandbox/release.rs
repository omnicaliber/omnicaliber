//! GitHub release selection for components and policy data.
use super::{LOCK, MAX_JSON, MAX_WASM, Manifest, digest, identifier, read, runtime::Runtime};
use anyhow::{Context, Result, bail, ensure};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};

#[derive(clap::Args)]
pub(crate) struct Selection {
    /// GitHub repository URL.
    repository: String,
    /// Require this exact tag, subject to the same cooldown.
    #[arg(long)]
    tag: Option<String>,
    /// Comma-separated export names to enable.
    #[arg(long = "export", value_delimiter = ',')]
    exports: Vec<String>,
    /// Approve the exact SHA-256 printed by the review command.
    #[arg(long, value_name = "SHA256")]
    approve: Option<String>,
}

const fn week() -> u64 {
    604_800
}
const fn yes() -> bool {
    true
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Policy {
    repository: String,
    workflow: String,
    cache: PathBuf,
    trusted_root: Option<PathBuf>,
    pub(super) lock_sha256: Option<String>,
    #[serde(default = "week")]
    minimum_release_age_seconds: u64,
    #[serde(default = "yes")]
    pub(super) sandbox_only: bool,
    #[serde(default)]
    pub(super) allow_development: bool,
}

pub(super) fn policy() -> Result<Option<Policy>> {
    let Some(path) = std::env::var_os("OMNICALIBER_PLUGIN_POLICY").map(PathBuf::from) else {
        return Ok(None);
    };
    let cwd = std::env::current_dir()?.canonicalize()?;
    ensure!(
        path.is_absolute() && !path.canonicalize()?.starts_with(&cwd),
        "policy must be outside the checkout"
    );
    let policy: Policy = serde_json::from_slice(&read(&path, MAX_JSON)?)?;
    let (owner, repo) = policy
        .repository
        .split_once('/')
        .context("expected owner/repo")?;
    ensure!(
        identifier(owner) && identifier(&repo.replace('.', "_")) && repo != "." && repo != "..",
        "invalid repository"
    );
    ensure!(
        policy
            .workflow
            .starts_with(&format!("{}/.github/workflows/", policy.repository))
            && !policy.workflow.contains(".."),
        "expected publisher workflow path"
    );
    ensure!(
        policy.cache.is_absolute() && !policy.cache.starts_with(&cwd),
        "use an absolute host cache outside the checkout"
    );
    if policy.cache.try_exists()? {
        ensure!(
            !policy.cache.canonicalize()?.starts_with(&cwd),
            "cache resolves inside checkout"
        );
    }
    if let Some(root) = &policy.trusted_root {
        ensure!(
            root.is_absolute() && !root.canonicalize()?.starts_with(&cwd),
            "use a trusted root outside the checkout"
        );
    }
    Ok(Some(policy))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Source {
    repository: String,
    workflow: String,
    tag: String,
    release_id: u64,
    manifest_id: u64,
    component_id: u64,
    published_at: String,
    manifest_updated_at: String,
    component_updated_at: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Lock {
    pub(super) source: Source,
    manifest_sha256: String,
    pub(super) manifest: Manifest,
    pub(super) approved: Vec<String>,
}

impl Lock {
    fn bytes(&self) -> Result<Vec<u8>> {
        Ok(serde_json::to_vec_pretty(self)?)
    }
    fn directory(&self, policy: &Policy) -> Result<PathBuf> {
        Ok(policy.cache.join(digest(&self.bytes()?)))
    }
    fn check(&self, manifest: &[u8], component: &[u8]) -> Result<()> {
        ensure!(
            digest(manifest) == self.manifest_sha256
                && Manifest::parse(manifest, component)? == self.manifest,
            "changed release assets"
        );
        Ok(())
    }
}

pub(super) fn locked(policy: &Policy) -> Result<Lock> {
    let raw = read(Path::new(LOCK), MAX_JSON)?;
    let hash = digest(&raw);
    let lock: Lock = serde_json::from_slice(&raw)?;
    ensure!(
        lock.source.repository == policy.repository && lock.source.workflow == policy.workflow,
        "publisher or workflow revoked"
    );
    if let Some(expected) = &policy.lock_sha256 {
        ensure!(expected == &hash, "lock differs from host approval");
    } else {
        ensure!(
            read(&policy.cache.join(&hash).join("approved"), MAX_JSON)
                .context("pin lock_sha256 in the external policy or approve with plugin add")?
                == raw,
            "unapproved lock"
        );
    }
    ensure!(raw == lock.bytes()?, "noncanonical lock");
    Ok(lock)
}

pub(super) fn cached(policy: &Policy, lock: &Lock) -> Result<Vec<u8>> {
    let dir = lock.directory(policy)?;
    ensure!(
        read(&dir.join("approved"), MAX_JSON)? == lock.bytes()?,
        "missing verification receipt"
    );
    let bytes = read(&dir.join("guest.wasm"), MAX_WASM)?;
    lock.check(&read(&dir.join("manifest.json"), MAX_JSON)?, &bytes)?;
    Ok(bytes)
}

fn atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(path.parent().context("missing parent")?)?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}

#[derive(Deserialize)]
struct Release {
    id: u64,
    tag_name: String,
    draft: bool,
    prerelease: bool,
    published_at: Option<String>,
    assets: Vec<Asset>,
}
#[derive(Deserialize)]
struct Asset {
    id: u64,
    name: String,
    updated_at: String,
    state: String,
}

fn asset<'a>(release: &'a Release, name: &str) -> Option<&'a Asset> {
    let mut matches = release
        .assets
        .iter()
        .filter(|a| a.name == name && a.state == "uploaded");
    let one = matches.next()?;
    matches.next().is_none().then_some(one)
}

fn eligible(
    release: &Release,
    policy: &Policy,
    now: Timestamp,
    tag: Option<&str>,
) -> Result<Source> {
    ensure!(
        !release.draft && tag.map_or(!release.prerelease, |t| t == release.tag_name),
        "not a matching published release"
    );
    let manifest = asset(release, "manifest.json").context("missing or duplicate manifest.json")?;
    let component = asset(release, "guest.wasm").context("missing or duplicate guest.wasm")?;
    let published = release
        .published_at
        .as_ref()
        .context("missing publication time")?;
    for time in [published, &manifest.updated_at, &component.updated_at] {
        let age = now.as_nanosecond() - time.parse::<Timestamp>()?.as_nanosecond();
        ensure!(
            age >= i128::from(policy.minimum_release_age_seconds) * 1_000_000_000,
            "release {} is still cooling down (minimum {} seconds from {time})",
            release.tag_name,
            policy.minimum_release_age_seconds
        );
    }
    Ok(Source {
        repository: policy.repository.clone(),
        workflow: policy.workflow.clone(),
        tag: release.tag_name.clone(),
        release_id: release.id,
        manifest_id: manifest.id,
        component_id: component.id,
        published_at: published.clone(),
        manifest_updated_at: manifest.updated_at.clone(),
        component_updated_at: component.updated_at.clone(),
    })
}

pub(crate) fn policy_asset(bytes: &[u8], tag: Option<&str>, name: &str) -> Result<(String, u64)> {
    let release: Release = serde_json::from_slice(bytes)?;
    ensure!(
        !release.draft
            && release.published_at.is_some()
            && tag.map_or(!release.prerelease, |t| t == release.tag_name),
        "expected a matching published release"
    );
    let id = asset(&release, name)
        .context("missing or duplicate policy asset")?
        .id;
    Ok((release.tag_name, id))
}

pub(crate) async fn download(path: &str, limit: usize, binary: bool) -> Result<Vec<u8>> {
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .https_only(true)
        .timeout(Duration::from_secs(45))
        .user_agent("omnicaliber")
        .build()?;
    let mut url = reqwest::Url::parse(&format!("https://api.github.com/repos/{path}"))?;
    for _ in 0..=3 {
        let mut request = client.get(url.clone());
        if url.host_str() == Some("api.github.com") && url.port_or_known_default() == Some(443) {
            if binary {
                request = request.header("Accept", "application/octet-stream");
            }
            if let Ok(token) = std::env::var("GH_TOKEN") {
                request = request.bearer_auth(token);
            }
        }
        let mut response = request.send().await.map_err(reqwest::Error::without_url)?;
        if response.status().is_redirection() {
            let location = response
                .headers()
                .get("location")
                .context("redirect without location")?
                .to_str()?;
            url = url.join(location)?;
            ensure!(
                binary
                    && matches!(
                        url.host_str(),
                        Some(
                            "release-assets.githubusercontent.com"
                                | "objects.githubusercontent.com"
                        )
                    )
                    && url.scheme() == "https"
                    && url.port_or_known_default() == Some(443),
                "unexpected release redirect"
            );
            continue;
        }
        ensure!(
            response.status().is_success(),
            "GitHub returned {}",
            response.status()
        );
        let mut bytes = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(reqwest::Error::without_url)?
        {
            ensure!(
                bytes.len() + chunk.len() <= limit,
                "GitHub response too large"
            );
            bytes.extend_from_slice(&chunk);
        }
        return Ok(bytes);
    }
    bail!("too many release redirects")
}

async fn resolve(policy: &Policy, tag: Option<&str>) -> Result<Source> {
    let now = Timestamp::now();
    let base = format!("{}/releases", policy.repository);
    if let Some(tag) = tag {
        ensure!(
            identifier(&tag.replace('.', "_")) && tag != "." && tag != "..",
            "invalid release tag"
        );
        let bytes = download(&format!("{base}/tags/{tag}"), 2 << 20, false).await?;
        return eligible(&serde_json::from_slice(&bytes)?, policy, now, Some(tag));
    }
    let bytes = download(&format!("{base}?per_page=100"), 4 << 20, false).await?;
    let releases: Vec<Release> = serde_json::from_slice(&bytes)?;
    releases
        .iter()
        .filter_map(|r| eligible(r, policy, now, None).ok())
        .max_by_key(|s| s.published_at.parse::<Timestamp>().ok())
        .context(
            "no eligible full release among the first 100 releases after applying the cooldown",
        )
}

struct Bundle {
    manifest: Vec<u8>,
    component: Vec<u8>,
}
impl Bundle {
    async fn load(source: &Source, from: Option<&Path>) -> Result<Self> {
        if let Some(dir) = from {
            return Ok(Self {
                manifest: read(&dir.join("manifest.json"), MAX_JSON)?,
                component: read(&dir.join("guest.wasm"), MAX_WASM)?,
            });
        }
        let base = format!("{}/releases/assets", source.repository);
        Ok(Self {
            manifest: download(&format!("{base}/{}", source.manifest_id), MAX_JSON, true).await?,
            component: download(&format!("{base}/{}", source.component_id), MAX_WASM, true).await?,
        })
    }

    async fn verify(&self, policy: &Policy, source: &Source, from: Option<&Path>) -> Result<()> {
        let temp = tempfile::tempdir()?;
        for (name, bytes) in [
            ("manifest.json", &self.manifest),
            ("guest.wasm", &self.component),
        ] {
            fs::write(temp.path().join(name), bytes)?;
            let mut command = tokio::process::Command::new("gh");
            command
                .current_dir(temp.path())
                .kill_on_drop(true)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .env("GH_PROMPT_DISABLED", "1")
                .env("GH_HOST", "github.com")
                .env("GH_NO_UPDATE_NOTIFIER", "1")
                .args([
                    "attestation",
                    "verify",
                    name,
                    "--repo",
                    &policy.repository,
                    "--signer-workflow",
                    &policy.workflow,
                    "--deny-self-hosted-runners",
                    "--source-ref",
                    &format!("refs/tags/{}", source.tag),
                ]);
            if let Some(dir) = from {
                let evidence = read(&dir.join(format!("{name}.jsonl")), 4 << 20)?;
                fs::write(temp.path().join("evidence.jsonl"), evidence)?;
                command
                    .args(["--bundle", "evidence.jsonl", "--custom-trusted-root"])
                    .arg(
                        policy
                            .trusted_root
                            .as_ref()
                            .context("offline verification requires trusted_root")?,
                    );
            }
            let status = tokio::time::timeout(Duration::from_secs(60), command.status())
                .await
                .context("attestation timeout")??;
            ensure!(
                status.success(),
                "missing or invalid attestation for {name}"
            );
        }
        Ok(())
    }

    fn store(&self, lock: &Lock, policy: &Policy) -> Result<()> {
        let dir = lock.directory(policy)?;
        fs::create_dir_all(&dir)?;
        atomic(&dir.join("manifest.json"), &self.manifest)?;
        atomic(&dir.join("guest.wasm"), &self.component)?;
        atomic(&dir.join("approved"), &lock.bytes()?)
    }
}

pub(super) async fn install(policy: &Policy, args: Selection, update: bool) -> Result<()> {
    ensure!(
        args.repository == format!("https://github.com/{}", policy.repository),
        "repository not trusted"
    );
    ensure!(
        Path::new(LOCK).try_exists()? == update,
        "use add for a new lock and update for an existing lock"
    );
    let source = resolve(policy, args.tag.as_deref()).await?;
    let bundle = Bundle::load(&source, None).await?;
    bundle.verify(policy, &source, None).await?;
    let manifest = Manifest::parse(&bundle.manifest, &bundle.component)?;
    if update {
        let previous = locked(policy)?;
        ensure!(
            previous.manifest.id == manifest.id,
            "update changes plugin identity"
        );
    }
    let lock = Lock {
        source,
        manifest_sha256: digest(&bundle.manifest),
        manifest,
        approved: args.exports,
    };
    let raw = lock.bytes()?;
    ensure!(raw.len() <= MAX_JSON, "oversized lock");
    let hash = digest(&raw);
    println!("{}", std::str::from_utf8(&raw)?);
    for export in &lock.manifest.exports {
        println!("{} requests {}", export.name(), export.input());
    }
    println!("Review SHA-256 {hash}");
    let Some(approved) = args.approve else {
        return Ok(());
    };
    ensure!(approved == hash, "approval differs from review");
    ensure!(
        policy.lock_sha256.as_ref().is_none_or(|p| p == &hash),
        "external policy pins a different lock"
    );
    activate(policy, &lock, &bundle, &std::env::current_dir()?)
}

fn activate(policy: &Policy, lock: &Lock, bundle: &Bundle, project: &Path) -> Result<()> {
    let crate::Loaded {
        mut config, root, ..
    } = crate::read_config_from(None, project).map_err(anyhow::Error::msg)?;
    if policy.sandbox_only {
        config.sandbox_only().map_err(anyhow::Error::msg)?;
    }
    let exports = lock.manifest.select(&lock.approved)?;
    lock.manifest.register(&mut config, &exports)?;
    config
        .compile(
            &crate::composition::registry().map_err(anyhow::Error::msg)?,
            &root,
        )
        .map_err(anyhow::Error::msg)?;
    Runtime::new(Ok(bundle.component.clone()), lock.manifest.limits).prepare()?;
    bundle.store(lock, policy)?;
    atomic(&project.join(LOCK), &lock.bytes()?)
}

pub(super) async fn fetch(policy: &Policy, from: Option<&Path>) -> Result<()> {
    let lock = locked(policy)?;
    let bundle = Bundle::load(&lock.source, from).await?;
    lock.check(&bundle.manifest, &bundle.component)?;
    bundle.verify(policy, &lock.source, from).await?;
    bundle.store(&lock, policy)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fixture() -> Result<(Policy, Release)> {
        let policy = serde_json::from_value(json!({
            "repository":"example/notes","workflow":"example/notes/.github/workflows/release.yml","cache":"/cache"
        }))?;
        let time = "2026-12-01T00:00:00Z";
        let release = serde_json::from_value(json!({
            "id":1,"tag_name":"v1","prerelease":false,"draft":false,"published_at":time,
            "assets":[{"id":2,"name":"manifest.json","state":"uploaded","updated_at":time},
                {"id":3,"name":"guest.wasm","state":"uploaded","updated_at":time}]
        }))?;
        Ok((policy, release))
    }

    #[test]
    fn cooldown_includes_exact_tags_and_replaced_assets() -> Result<()> {
        let (mut policy, mut release) = fixture()?;
        let now = "2026-12-08T00:00:00Z".parse()?;
        assert_eq!(policy.minimum_release_age_seconds, 604_800);
        assert!(policy.sandbox_only && !policy.allow_development);
        for tag in [None, Some("v1")] {
            eligible(&release, &policy, now, tag)?;
            assert!(eligible(&release, &policy, "2026-12-07T23:59:59Z".parse()?, tag).is_err());
        }
        for index in 0..2 {
            let old = std::mem::replace(
                &mut release.assets[index].updated_at,
                "2026-12-07T00:00:00Z".into(),
            );
            assert!(eligible(&release, &policy, now, Some("v1")).is_err());
            release.assets[index].updated_at = old;
        }
        policy.minimum_release_age_seconds = 0;
        eligible(&release, &policy, "2026-12-01T00:00:00Z".parse()?, None)?;
        assert!(eligible(&release, &policy, "2026-11-30T00:00:00Z".parse()?, None).is_err());
        release.published_at = None;
        assert!(eligible(&release, &policy, now, None).is_err());
        Ok(())
    }

    #[test]
    fn rejected_updates_preserve_the_working_lock() -> Result<()> {
        let (mut policy, release) = fixture()?;
        let temp = tempfile::tempdir()?;
        let project = temp.path();
        policy.cache = project.join("cache");
        let source = eligible(&release, &policy, "2026-12-08T00:00:00Z".parse()?, None)?;
        let bundle = Bundle {
            manifest: vec![],
            component: vec![],
        };
        let lock = Lock {
            source,
            manifest_sha256: String::new(),
            manifest: serde_json::from_value(json!({
                "id":"sample","version":"2.0.0","protocol":2,"world":"omnicaliber:plugin/worker@1.0.0",
                "limits":{"fuel":100,"memory_mib":5,"deadline_ms":10},"sha256":"new",
                "exports":[{"name":"glyph","role":"image-ocr@1"}]
            }))?,
            approved: vec!["glyph".into()],
        };
        fs::write(project.join(LOCK), "original")?;
        for (config, expected) in [
            (json!({"rules":{"sample/removed":{}}}), "sample/removed"),
            (
                json!({"rules":{},"extractors":{"image-ocr":null}}),
                "conflicting image-ocr",
            ),
        ] {
            fs::write(project.join("omnicaliber.json"), config.to_string())?;
            let error = activate(&policy, &lock, &bundle, project)
                .err()
                .context("unexpected activation")?;
            assert!(error.to_string().contains(expected), "{error}");
            assert_eq!(fs::read_to_string(project.join(LOCK))?, "original");
            assert!(!policy.cache.exists());
        }
        Ok(())
    }

    #[test]
    fn cache_needs_both_digests_and_a_receipt() -> Result<()> {
        let (mut policy, release) = fixture()?;
        let temp = tempfile::tempdir()?;
        policy.cache = temp.path().into();
        let source = eligible(&release, &policy, "2026-12-08T00:00:00Z".parse()?, None)?;
        let component = b"portable".to_vec();
        let manifest = serde_json::to_vec(&json!({
            "id":"sample","version":"1.0.0","protocol":2,"world":"omnicaliber:plugin/worker@1.0.0",
            "limits":{"fuel":100,"memory_mib":5,"deadline_ms":10},"sha256":digest(&component),
            "exports":[{"name":"check","role":"prose-rule","options":{}}]
        }))?;
        let lock = Lock {
            source,
            manifest_sha256: digest(&manifest),
            manifest: Manifest::parse(&manifest, &component)?,
            approved: vec!["check".into()],
        };
        let bundle = Bundle {
            manifest,
            component,
        };
        assert!(cached(&policy, &lock).is_err());
        bundle.store(&lock, &policy)?;
        assert_eq!(cached(&policy, &lock)?, bundle.component);
        for name in ["guest.wasm", "manifest.json", "approved"] {
            fs::write(lock.directory(&policy)?.join(name), b"changed")?;
            assert!(cached(&policy, &lock).is_err());
            bundle.store(&lock, &policy)?;
        }
        Ok(())
    }
}
