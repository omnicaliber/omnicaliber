//! Check extracted comments with prose policies and an explicit reference inventory.
mod code_comment_docs;
mod support;

use clap::Parser;
use omnicaliber_core::execution::Services;
use omnicaliber_core::{
    config::Config,
    plugins::{Cancellation, Host},
    references::{ArtifactRef, Inventory, ReferenceIndex},
};
use std::{
    path::{Path, PathBuf},
    process::ExitCode,
};

#[derive(Parser)]
struct Args {
    #[arg(long, default_value = "examples/plugins/code-comments-policy.json")]
    policy: PathBuf,
    #[arg(long)]
    config: PathBuf,
    #[arg(long)]
    inventory: PathBuf,
    /// Fresh compiler-produced Rustdoc inventory, with source snapshot digests.
    #[arg(long)]
    rustdoc_inventory: Option<PathBuf>,
    #[arg(long, default_value = "self")]
    project: String,
    #[arg(long, default_value = ".")]
    root: PathBuf,
    #[arg(required = true)]
    files: Vec<PathBuf>,
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    match run().await {
        Ok(code) => ExitCode::from(code),
        Err(error) => {
            eprintln!("{error}");
            ExitCode::from(2)
        }
    }
}

async fn run() -> Result<u8, String> {
    let args = Args::parse();
    let urls = omnicaliber_core::url_fetch::UrlRetrieval::new(
        std::sync::Arc::new(omnicaliber_core::url_fetch::HttpFetcher::new(None, 5)?),
        omnicaliber_core::url_fetch::CacheStorage::Memory,
    );
    let host = Host::load(&support::registry()?, &args.policy)?;
    let config: Config = read_json(&args.config)?;
    let inventory: Inventory = read_json(&args.inventory)?;
    let documentation: Option<code_comment_docs::Inventory> = args
        .rustdoc_inventory
        .as_deref()
        .map(read_json)
        .transpose()?;
    let targets = inventory.targets.clone();
    let index = ReferenceIndex::new(inventory)?;
    let root = std::fs::canonicalize(args.root).map_err(|e| e.to_string())?;
    let cancel = Cancellation::default();
    let mut findings = 0;
    let mut errors = 0;
    for path in &args.files {
        let checked = async {
            let source = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
            let absolute = std::fs::canonicalize(path).map_err(|e| e.to_string())?;
            let relative = absolute
                .strip_prefix(&root)
                .map_err(|e| e.to_string())?
                .to_str()
                .ok_or("non-UTF-8 path")?;
            let target: &ArtifactRef = targets
                .iter()
                .find(|t| t.project == args.project && t.path == relative)
                .ok_or("code file is outside reference inventory")?;
            if let Some(documentation) = &documentation {
                let snapshot = omnicaliber_core::artifacts::evidence::Snapshot::new(source.as_bytes());
                if documentation.sources.get(relative).map(String::as_str) != Some(snapshot.digest()) {
                    return Err("Rustdoc inventory does not cover the current source snapshot".into());
                }
            }
            let extraction = host.extract_comments(path, &source, &cancel).await?;
            let documentation = documentation.as_ref()
                .map(|inventory| inventory.for_extraction(relative, &source, &extraction, &index)).transpose()?;
            omnicaliber_core::execution::comments::lint(
                &support::registry()?,
                &source,
                &extraction,
                &config,
                Services { provider: None, urls: Some(&urls), issues: None, project: None },
                Some(
                    omnicaliber_core::execution::comments::CommentReferences {
                        from: target,
                        language: omnicaliber_core::execution::comments::Language::from_path(path),
                        index: &index,
                        documentation: documentation.as_ref().map(|inventory| inventory as &dyn omnicaliber_core::execution::comments::DocumentationReferences),
                    },
                ),
                &cancel,
            )
            .await
        }
        .await;
        match checked {
            Ok(report) => {
                for finding in report.artifacts()[0].findings() {
                    findings += 1;
                    println!(
                        "{}:{}: {}: {}",
                        path.display(),
                        finding.primary().span.start,
                        finding.rule_id,
                        finding.message
                    );
                }
                for error in report.artifacts()[0].execution_errors() {
                    errors += 1;
                    eprintln!("{}: {error}", path.display());
                }
            }
            Err(error) => {
                errors += 1;
                eprintln!("{}: {error}", path.display());
            }
        }
    }
    println!(
        "{} files; {findings} findings; {errors} execution failures",
        args.files.len()
    );
    Ok(if errors > 0 {
        2
    } else {
        u8::from(findings > 0)
    })
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
}
