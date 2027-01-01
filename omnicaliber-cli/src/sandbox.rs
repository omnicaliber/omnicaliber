//! Release pins and host-selected local components for native CLI runs.
mod release;
pub(crate) use release::{download, policy_asset};
mod runtime;

use anyhow::{Context, Result, bail, ensure};
use omnicaliber_core::{
    config::{Config, RuleConfig},
    plugins::Host,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    fs,
    io::Read,
    path::{Path, PathBuf},
    sync::Arc,
};

const MAX_WASM: usize = 32 << 20;
const MAX_JSON: usize = 128 << 10;
pub(crate) const LOCK: &str = "omnicaliber.plugins.lock";

#[derive(clap::Subcommand)]
pub(crate) enum Command {
    /// Review or install selected exports from a GitHub Release.
    Add(release::Selection),
    /// Review or replace the current release pin.
    Update(release::Selection),
    /// Verify pinned assets and prepare the offline cache.
    Fetch {
        /// Use the exact versions in omnicaliber.plugins.lock.
        #[arg(long, required = true)]
        locked: bool,
        /// Directory with both assets and their attestation bundles.
        #[arg(long)]
        from: Option<PathBuf>,
    },
    /// Print the pin, grants and cache verification status without executing code.
    Inspect,
    /// Run an unsigned local component against named fixtures.
    TestComponent {
        manifest: PathBuf,
        /// Choose the output format for the report.
        #[arg(long, value_enum)]
        output_format: Option<crate::OutputFormat>,
        #[arg(required = true, last = true)]
        files: Vec<PathBuf>,
    },
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Limits {
    memory_mib: usize,
    fuel: u64,
    deadline_ms: u64,
}
impl Limits {
    fn validate(self) -> Result<()> {
        ensure!(
            (1..=256).contains(&self.memory_mib)
                && (1..=100_000_000).contains(&self.fuel)
                && (1..=5000).contains(&self.deadline_ms),
            "unsupported component limits"
        );
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "role", deny_unknown_fields)]
enum Export {
    #[serde(rename = "prose-rule")]
    Rule { name: String, options: Value },
    #[serde(rename = "mapped-prose@1")]
    Adapter { name: String, extension: String },
    #[serde(rename = "image-ocr@1")]
    Ocr { name: String },
}
impl Export {
    const fn input(&self) -> &'static str {
        match self {
            Self::Rule { .. } => "decoded prose and snapshot",
            Self::Adapter { .. } => "full source text and snapshot",
            Self::Ocr { .. } => "image bytes and snapshot",
        }
    }

    fn name(&self) -> &str {
        match self {
            Self::Rule { name, .. } | Self::Adapter { name, .. } | Self::Ocr { name } => name,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Manifest {
    id: String,
    version: String,
    world: String,
    protocol: u32,
    sha256: String,
    limits: Limits,
    exports: Vec<Export>,
}

pub(crate) fn digest(bytes: &[u8]) -> String {
    omnicaliber_core::artifacts::evidence::Snapshot::new(bytes)
        .digest()
        .to_owned()
}

pub(crate) fn read(path: &Path, max: usize) -> Result<Vec<u8>> {
    let metadata = path
        .symlink_metadata()
        .with_context(|| format!("reading {}", path.display()))?;
    ensure!(
        metadata.is_file() && metadata.len() <= max as u64,
        "expected a bounded regular file at {}",
        path.display()
    );
    let file = fs::File::open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let opened = file.metadata()?;
        ensure!(
            (metadata.dev(), metadata.ino()) == (opened.dev(), opened.ino()),
            "bundle file changed while opening"
        );
        ensure!(metadata.nlink() == 1, "hard-linked bundle file");
    }
    let mut data = Vec::new();
    file.take(max as u64 + 1).read_to_end(&mut data)?;
    ensure!(data.len() <= max, "oversized {}", path.display());
    Ok(data)
}

fn identifier(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 100
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

impl Manifest {
    fn parse(bytes: &[u8], component: &[u8]) -> Result<Self> {
        let manifest: Self = serde_json::from_slice(bytes)?;
        ensure!(
            manifest.sha256 == digest(component),
            "component digest mismatch, rebuild the bundle"
        );
        ensure!(
            manifest.world == "omnicaliber:plugin/worker@1.0.0" && manifest.protocol == 2,
            "unsupported WIT world or worker protocol"
        );
        manifest.limits.validate()?;
        let mut names = BTreeSet::new();
        let mut views = BTreeSet::new();
        ensure!(
            !manifest.exports.is_empty() && identifier(&manifest.id),
            "missing exports or invalid ID"
        );
        for export in &manifest.exports {
            ensure!(
                identifier(export.name()) && names.insert(export.name()),
                "invalid or conflicting export"
            );
            match export {
                Export::Rule { options, .. } => {
                    ensure!(options.is_object(), "expected rule options");
                }
                Export::Adapter { extension, .. } => ensure!(
                    identifier(extension) && views.insert(extension.as_str()),
                    "conflicting or invalid format"
                ),
                Export::Ocr { .. } => ensure!(views.insert("@ocr"), "conflicting image-ocr"),
            }
        }
        Ok(manifest)
    }

    fn select(&self, names: &[String]) -> Result<Vec<Export>> {
        let selected: Vec<_> = self
            .exports
            .iter()
            .filter(|e| names.iter().any(|n| n == e.name()))
            .cloned()
            .collect();
        ensure!(
            !selected.is_empty() && selected.len() == names.len(),
            "select distinct declared exports"
        );
        Ok(selected)
    }

    fn register(&self, config: &mut Config, exports: &[Export]) -> Result<()> {
        let mut declaration = json!({"id":self.id,"version":self.version,"protocol":self.protocol,"rules":{},"adapters":{}});
        let mut formats = Vec::new();

        for export in exports {
            match export {
                Export::Rule { name, options } => {
                    declaration["rules"][name] =
                        json!({"requires":["prose"],"options_schema":{"type":"object"}});
                    config
                        .rules
                        .entry(format!("{}/{name}", self.id))
                        .or_insert_with(|| {
                            let mut rule = RuleConfig::default();
                            rule.options = Some(options.clone());
                            rule
                        });
                }
                Export::Adapter { name, extension } => {
                    declaration["adapters"][name] =
                        json!({"provides":["prose"],"options_schema":{"type":"object"}});
                    formats.push((extension.clone(), name.clone()));
                }
                Export::Ocr { .. } => {
                    ensure!(
                        !config.extractors.0.contains_key("image-ocr"),
                        "conflicting image-ocr registration"
                    );
                }
            }
        }
        config
            .register_component(declaration, self.sha256.clone(), formats)
            .map_err(anyhow::Error::msg)?;
        Ok(())
    }
}

pub(crate) struct Installation {
    pub(crate) provenance: Value,
    manifest: Manifest,
    exports: Vec<Export>,
    runtime: Arc<dyn omnicaliber_core::plugins::Component>,
    sandbox_only: bool,
}

impl Installation {
    pub(crate) fn ocr_only(&self) -> bool {
        matches!(self.exports.as_slice(), [Export::Ocr { .. }])
    }

    pub(crate) fn configure(&self, config: &mut Config) -> Result<(), String> {
        if self.sandbox_only {
            config.sandbox_only()?;
        }
        self.manifest
            .register(config, &self.exports)
            .map_err(|e| e.to_string())?;
        Ok(())
    }
    pub(crate) fn attach(&self, host: Host) -> Result<Host, String> {
        let ocr = self.exports.iter().find_map(|e| {
            if let Export::Ocr { name } = e {
                Some(name.clone())
            } else {
                None
            }
        });
        host.with_component(self.runtime.clone(), ocr)
    }
}

fn local(path: &Path, pin: Option<(&str, &release::Lock)>) -> Result<Installation> {
    ensure!(
        path.file_name().is_some_and(|n| n == "manifest.json"),
        "select a bundle manifest.json"
    );
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        ensure!(
            parent.symlink_metadata()?.is_dir(),
            "select a real bundle directory"
        );
    }
    let component = read(&path.with_file_name("guest.wasm"), MAX_WASM)?;
    let manifest = Manifest::parse(&read(path, MAX_JSON)?, &component)?;
    let exports = if let Some((id, lock)) = pin {
        ensure!(
            manifest.id == id && id == lock.manifest.id,
            "override ID mismatch"
        );
        let selected = manifest.select(&lock.approved)?;
        ensure!(
            selected == lock.manifest.select(&lock.approved)?
                && manifest.limits == lock.manifest.limits,
            "override changes approved exports or limits"
        );
        selected
    } else {
        manifest.exports.clone()
    };
    let provenance = json!({"runtime":"wasmtime","source":path,"verification":"unverified local build","id":manifest.id,"sha256":manifest.sha256,"grants":exports,"limits":manifest.limits});
    eprintln!("{provenance}");
    let runtime = Arc::new(runtime::Runtime::new(Ok(component), manifest.limits));
    Ok(Installation {
        provenance,
        manifest,
        exports,
        runtime,
        sandbox_only: true,
    })
}

pub(crate) fn resolve(
    test: Option<&Path>,
    replacement: Option<&str>,
) -> Result<Option<Installation>> {
    let policy = release::policy()?;
    if test.is_some() || replacement.is_some() {
        ensure!(
            policy.as_ref().is_none_or(|p| p.allow_development),
            "host policy forbids local builds"
        );
    }
    if let Some(path) = test {
        ensure!(replacement.is_none(), "choose a test or an override");
        return local(path, None).map(Some);
    }
    if !Path::new(LOCK).try_exists()? && replacement.is_none() {
        ensure!(
            policy.as_ref().is_none_or(|p| p.lock_sha256.is_none()),
            "missing required {LOCK}"
        );
        return Ok(None);
    }
    let policy = policy.context("set OMNICALIBER_PLUGIN_POLICY to an external trust policy")?;
    let lock = release::locked(&policy)?;
    if let Some(value) = replacement {
        let (id, path) = value.split_once('=').context("expected ID=manifest.json")?;
        return local(Path::new(path), Some((id, &lock))).map(Some);
    }
    let exports = lock.manifest.select(&lock.approved)?;
    let bytes = release::cached(&policy, &lock).context("run omnicaliber plugin fetch --locked");
    let provenance = json!({"runtime":"wasmtime","source":lock.source,"verification":if bytes.is_ok(){"verified"}else{"unavailable"},"id":lock.manifest.id,"sha256":lock.manifest.sha256,"grants":exports,"limits":lock.manifest.limits});
    eprintln!("{provenance}");
    let runtime = Arc::new(runtime::Runtime::new(bytes, lock.manifest.limits));
    Ok(Some(Installation {
        provenance,
        manifest: lock.manifest,
        exports,
        runtime,
        sandbox_only: policy.sandbox_only,
    }))
}

pub(crate) async fn run(command: Command) -> Result<u8, String> {
    manage(command).await.map_err(|e| format!("{e:#}"))
}

async fn manage(command: Command) -> Result<u8> {
    let policy =
        release::policy()?.context("set OMNICALIBER_PLUGIN_POLICY to an external trust policy")?;
    match command {
        Command::Add(args) => release::install(&policy, args, false).await?,
        Command::Update(args) => release::install(&policy, args, true).await?,
        Command::Fetch { from, .. } => release::fetch(&policy, from.as_deref()).await?,
        Command::Inspect => {
            let lock = release::locked(&policy)?;
            let bytes = release::cached(&policy, &lock);
            let details = json!({
                "runtime":"wasmtime",
                "lock":lock,
                "grants":lock.manifest.select(&lock.approved)?,
                "verification":if bytes.is_ok(){"verified"}else{"unavailable"}
            });
            println!("{}", serde_json::to_string_pretty(&details)?);
            bytes.context("run omnicaliber plugin fetch --locked")?;
        }
        Command::TestComponent { .. } => bail!("local tests need fixtures"),
    }
    Ok(0)
}

pub(crate) async fn serve() -> Result<u8, String> {
    runtime::serve()
        .await
        .map(|()| 0)
        .map_err(|e| format!("{e:#}"))
}

pub(crate) fn external_only() -> Result<bool, String> {
    release::policy()
        .map(|p| p.is_some_and(|p| p.sandbox_only))
        .map_err(|e| format!("{e:#}"))
}

#[cfg(test)]
pub(crate) fn test_ocr(runtime: Arc<dyn omnicaliber_core::plugins::Component>) -> Installation {
    let exports = vec![Export::Ocr {
        name: "glyph".into(),
    }];
    Installation {
        provenance: Value::Null,
        manifest: Manifest {
            id: "ocr".into(),
            version: "1.0.0".into(),
            world: "omnicaliber:plugin/worker@1.0.0".into(),
            protocol: 2,
            sha256: digest(b"test"),
            limits: Limits {
                memory_mib: 1,
                fuel: 100,
                deadline_ms: 100,
            },
            exports: exports.clone(),
        },
        runtime,
        exports,
        sandbox_only: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn component_ocr_requires_an_available_runtime_and_skips_planning() -> Result<()> {
        use clap::Parser as _;
        use omnicaliber_core::plugins::Component as _;
        let runtime = Arc::new(runtime::Runtime::new(
            Err(anyhow::anyhow!("missing receipt")),
            Limits {
                memory_mib: 1,
                fuel: 100,
                deadline_ms: 100,
            },
        ));
        assert!(
            runtime
                .ocr_cache_dependencies(&crate::Cancellation::default())
                .is_err()
        );
        let mut installation = test_ocr(runtime);
        assert!(installation.ocr_only());
        let mut config = Config::default();
        installation
            .configure(&mut config)
            .map_err(anyhow::Error::msg)?;
        let dir = tempfile::tempdir()?;
        let (host, _) = crate::compile_policy(config, dir.path()).map_err(anyhow::Error::msg)?;
        let args = crate::Arguments::try_parse_from([
            "check",
            "--plan",
            "--budget",
            "budget.json5",
            "image.png",
        ])?;
        let host = installation.attach(host).map_err(anyhow::Error::msg)?;
        let host = crate::attach_caches(host, &args).map_err(anyhow::Error::msg)?;
        assert!(host.view_cache().is_none());
        installation.exports.push(Export::Rule {
            name: "other".into(),
            options: json!({}),
        });
        assert!(!installation.ocr_only());
        Ok(())
    }

    #[test]
    fn strict_manifest_and_grants() -> Result<()> {
        let bytes = b"portable";
        let mut value = json!({
            "id":"sample","version":"1.0.0","protocol":2,"world":"omnicaliber:plugin/worker@1.0.0",
            "limits":{"fuel":100,"memory_mib":5,"deadline_ms":10},"sha256":digest(bytes),
            "exports":[{"name":"check","role":"prose-rule","options":{}}]
        });
        let parse = |v: &Value| Manifest::parse(&serde_json::to_vec(v)?, bytes);
        let manifest = parse(&value)?;
        assert!(manifest.select(&["unknown".into()]).is_err());
        assert!(manifest.select(&["check".into(), "check".into()]).is_err());
        for (field, invalid) in [
            ("protocol", json!(1)),
            ("sha256", json!("changed")),
            ("world", json!("unknown")),
            ("command", json!(["touch"])),
            ("filesystem", json!(true)),
        ] {
            let mut bad = value.clone();
            bad[field] = invalid;
            assert!(parse(&bad).is_err());
        }
        value["exports"][0]["role"] = json!("mapped-prose@2");
        assert!(parse(&value).is_err());
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn local_files_cannot_link_out_of_bundle() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("guest.wasm");
        let outside = tempfile::NamedTempFile::new()?;
        std::os::unix::fs::symlink(outside.path(), &path)?;
        assert!(read(&path, MAX_WASM).is_err());
        assert!(read(dir.path(), MAX_WASM).is_err());
        Ok(())
    }
}
