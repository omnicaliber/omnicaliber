//! Extractor configuration for each derivation (ADR 0056).
//!
//! A configuration's `extractors` block names the backend that performs each
//! [`crate::formats::DERIVATIONS`] edge. `check`, the LSP and MCP servers, and
//! the plugin host build their backends from the same [`Extractors`], so a
//! derivation has one implementation whichever host runs it.
use crate::formats::{DERIVATIONS, Derivation};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

/// Uncertainty about one part of an extraction, which hosts report beside
/// the findings over the extracted text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gap {
    /// Stable label within the extraction, such as `coverage` or `omission-0`.
    pub target: String,
    /// How the gap limits conclusions.
    pub status: GapStatus,
    /// Explanation for the report.
    pub reason: String,
}

/// How a [`Gap`] limits conclusions; hosts report it as an outcome status.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GapStatus {
    /// Part of the source could not be read.
    Failed,
    /// The extraction is usable but can't support an absence claim.
    Inconclusive,
}

/// A backend family an extractor can name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Backend {
    /// Poppler's `pdftotext`, `pdfimages`, or `pdftoppm`, by derivation.
    Poppler,
    /// Tesseract OCR with TSV output.
    Tesseract,
    /// Xberg's DOCX extraction JSON.
    Xberg,
    /// In-process extraction with no executable, such as DOCX media parts.
    Builtin,
    /// An executable speaking the derivation's versioned JSON adapter contract.
    Command,
    /// A component supplied by the host after approval.
    #[cfg(not(target_arch = "wasm32"))]
    #[serde(skip_deserializing)]
    Component,
}

impl Backend {
    const fn name(self) -> &'static str {
        match self {
            Self::Poppler => "poppler",
            Self::Tesseract => "tesseract",
            Self::Xberg => "xberg",
            Self::Builtin => "builtin",
            Self::Command => "command",
            #[cfg(not(target_arch = "wasm32"))]
            Self::Component => "component",
        }
    }
}

pub(crate) fn capture_stdin<I: serde::de::DeserializeOwned, T>(
    #[cfg(not(target_arch = "wasm32"))] step: Option<&crate::view_cache::CommandStep>,
    args: &[&str],
    source: &[u8],
    name: &str,
    run: impl FnOnce() -> Result<String, String>,
    validate: impl Fn(I) -> Result<T, String>,
    complete: impl Fn(&T) -> bool,
) -> Result<T, String> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let decode = |json| crate::view_cache::Captured::decode(json, name, &validate);
        let build = || run().and_then(decode);
        let output = match step {
            Some(step) => step.run(args, source, build, |json| decode(json).ok(), complete)?,
            None => build()?,
        };
        Ok(output.value)
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = (args, source, complete);
        validate(
            serde_json::from_str(&run()?)
                .map_err(|error| format!("invalid {name} JSON: {error}"))?,
        )
    }
}

/// How a command identifies dependencies beyond the host's inputs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum CacheKey {
    /// Ask the approved command for its current dependency fingerprint.
    Provider,
    /// Require a fresh observation on every invocation.
    Disabled,
}

/// One derivation's declared backend.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Extractor {
    /// Backend family.
    pub backend: Backend,
    /// Executable path relative to the configuration, or a name looked up on
    /// `PATH`. Omitted for Poppler and Tesseract, it names the usual tool.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<PathBuf>,
    /// Deadline per extraction subprocess, including pipe transfer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_seconds: Option<u64>,
    /// Bound on retained extractor output, for text derivations.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_limit_mib: Option<u32>,
    /// Optional policy for command dependencies.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_key: Option<CacheKey>,
    /// Recognition language, for OCR and transcription.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
}

/// The `extractors` block: entries keyed by derivation name. An entry replaces
/// that derivation's default, and `null` disables the derivation.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(transparent)]
pub struct ExtractorConfig(pub BTreeMap<String, Option<Extractor>>);

/// What each derivation accepts, and its default when the block omits it.
struct Contract {
    derivation: &'static str,
    backends: &'static [Backend],
    /// Backend and executable used when the configuration omits the entry.
    default: Option<(Backend, Option<&'static str>)>,
    /// Executable each non-command backend runs when `command` is omitted.
    executable: Option<&'static str>,
    /// Whether the derivation takes a recognition language.
    takes_language: bool,
    default_language: Option<&'static str>,
    output_limit: bool,
    timeout_seconds: u64,
}

const CONTRACTS: &[Contract] = &[
    Contract {
        derivation: "pdf-text",
        backends: &[Backend::Poppler],
        default: Some((Backend::Poppler, Some("pdftotext"))),
        executable: Some("pdftotext"),
        takes_language: false,
        default_language: None,
        output_limit: true,
        timeout_seconds: 60,
    },
    Contract {
        derivation: "pdf-embedded-images",
        backends: &[Backend::Poppler, Backend::Command],
        default: Some((Backend::Poppler, Some("pdfimages"))),
        executable: Some("pdfimages"),
        takes_language: false,
        default_language: None,
        output_limit: false,
        timeout_seconds: 60,
    },
    Contract {
        derivation: "pdf-rendered-pages",
        backends: &[Backend::Poppler],
        default: Some((Backend::Poppler, Some("pdftoppm"))),
        executable: Some("pdftoppm"),
        takes_language: false,
        default_language: None,
        output_limit: false,
        timeout_seconds: 60,
    },
    Contract {
        derivation: "docx-embedded-images",
        backends: &[Backend::Builtin, Backend::Command],
        default: Some((Backend::Builtin, None)),
        executable: None,
        takes_language: false,
        default_language: None,
        output_limit: false,
        timeout_seconds: 60,
    },
    Contract {
        derivation: "docx-text",
        backends: &[Backend::Xberg],
        default: None,
        executable: Some("xberg"),
        takes_language: false,
        default_language: None,
        output_limit: true,
        timeout_seconds: 60,
    },
    Contract {
        derivation: "image-ocr",
        backends: &[Backend::Tesseract, Backend::Command],
        default: Some((Backend::Tesseract, Some("tesseract"))),
        executable: Some("tesseract"),
        takes_language: true,
        default_language: Some("eng"),
        output_limit: false,
        timeout_seconds: 60,
    },
    Contract {
        derivation: "audio-transcript",
        backends: &[Backend::Command],
        default: None,
        executable: None,
        takes_language: true,
        default_language: None,
        output_limit: true,
        timeout_seconds: 600,
    },
];

fn contract(derivation: &str) -> Option<&'static Contract> {
    CONTRACTS
        .iter()
        .find(|contract| contract.derivation == derivation)
}

/// A validated extractor with its defaults filled in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resolved {
    #[cfg(not(target_arch = "wasm32"))]
    component_ocr: Option<crate::plugins::ComponentOcr>,
    /// Backend family.
    pub backend: Backend,
    /// Executable to run, absent for built-in backends. A bare name is looked
    /// up on `PATH` when the process starts.
    pub executable: Option<PathBuf>,
    /// Deadline per extraction subprocess.
    pub timeout: std::time::Duration,
    /// Bound on retained output in bytes, when configured.
    pub output_limit: Option<u64>,
    /// Command dependency policy after host approval.
    pub cache_key: Option<CacheKey>,
    /// Recognition language, when the derivation takes one.
    pub language: Option<String>,
}

/// Whether a host runs the programs that a configuration names.
///
/// A configuration usually comes from the repository being checked, so naming
/// a program there is a request to run that repository's code. Each host
/// decides, and the type has no default so that a new host can't skip the
/// decision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfiguredPrograms {
    /// Run them, as the CLI does.
    Allowed,
    /// Run only built-in backends and each backend's usual tool from `PATH`.
    Blocked {
        /// How a person allows them in this host, for the failure message.
        hint: &'static str,
    },
}

/// Every derivation's effective extractor, resolved against the configuration
/// directory. A derivation without an entry has no extractor, so routes through
/// it fail as unavailable.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Extractors {
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) views: Option<crate::view_cache::ViewCache>,
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) diagnostics: Option<crate::cache_diagnostics::Diagnostics>,
    entries: BTreeMap<&'static str, Resolved>,
    /// Derivations whose configured program this host won't run, and why. They
    /// have no entry, so no caller can reach the program.
    blocked: BTreeMap<&'static str, String>,
}

impl ExtractorConfig {
    /// Fill defaults and check each entry against its derivation's contract.
    /// Relative executables resolve against `root`. Entries that set `command`
    /// become unavailable when `programs` blocks them.
    ///
    /// # Errors
    /// Names the entry: an unknown derivation, an unsupported backend, a
    /// missing or forbidden command, or an out-of-range setting.
    pub fn resolve(&self, root: &Path, programs: ConfiguredPrograms) -> Result<Extractors, String> {
        for name in self.0.keys() {
            if contract(name).is_none() {
                let known: Vec<_> = DERIVATIONS.iter().map(|d| d.name).collect();
                return Err(format!(
                    "extractors.{name}: unknown derivation; expected one of {}",
                    known.join(", ")
                ));
            }
        }
        let mut entries = BTreeMap::new();
        let mut blocked = BTreeMap::new();
        for contract in CONTRACTS {
            let declared = match self.0.get(contract.derivation) {
                Some(Some(extractor)) => extractor.clone(),
                Some(None) => continue,
                None => match contract.default {
                    Some((backend, _)) => Extractor {
                        backend,
                        command: None,
                        timeout_seconds: None,
                        output_limit_mib: None,
                        language: None,
                        cache_key: None,
                    },
                    None => continue,
                },
            };
            let resolved = resolve_entry(contract, &declared, root)
                .map_err(|error| format!("extractors.{}: {error}", contract.derivation))?;
            match programs {
                ConfiguredPrograms::Blocked { hint } if declared.command.is_some() => {
                    blocked.insert(
                        contract.derivation,
                        format!(
                            "extractors.{} names a program, which isn't run here; {hint}",
                            contract.derivation
                        ),
                    );
                }
                _ => {
                    entries.insert(contract.derivation, resolved);
                }
            }
        }
        Ok(Extractors {
            entries,
            blocked,
            #[cfg(not(target_arch = "wasm32"))]
            views: None,
            #[cfg(not(target_arch = "wasm32"))]
            diagnostics: None,
        })
    }
}

fn resolve_entry(
    contract: &Contract,
    extractor: &Extractor,
    root: &Path,
) -> Result<Resolved, String> {
    let backend = extractor.backend;
    if !contract.backends.contains(&backend) {
        let accepted: Vec<_> = contract.backends.iter().map(|b| b.name()).collect();
        return Err(format!(
            "backend {} is not supported; expected {}",
            backend.name(),
            accepted.join(" or ")
        ));
    }
    let executable = match (backend, &extractor.command) {
        (Backend::Builtin, Some(_)) => return Err("the builtin backend takes no command".into()),
        (Backend::Builtin, None) => None,
        (_, Some(command)) if command.as_os_str().is_empty() => {
            return Err("command must not be empty".into());
        }
        (_, Some(command)) => Some(resolve_command(command, root)),
        (Backend::Command, None) => return Err("the command backend requires a command".into()),
        (_, None) => Some(PathBuf::from(
            contract
                .executable
                .ok_or("this backend requires a command")?,
        )),
    };
    let seconds = extractor
        .timeout_seconds
        .unwrap_or(contract.timeout_seconds);
    if !(1..=86_400).contains(&seconds) {
        return Err("timeout_seconds must be between 1 and 86400".into());
    }
    let output_limit = match extractor.output_limit_mib {
        Some(_) if !contract.output_limit => {
            return Err(
                "output_limit_mib applies only to pdf-text, docx-text, and audio-transcript".into(),
            );
        }
        Some(mib) if !(1..=4096).contains(&mib) => {
            return Err("output_limit_mib must be between 1 and 4096".into());
        }
        Some(mib) => Some(u64::from(mib) * 1_048_576),
        None => None,
    };
    let language = match &extractor.language {
        Some(_) if !contract.takes_language => {
            return Err("language applies only to OCR and transcription".into());
        }
        Some(language) if language.trim().is_empty() => {
            return Err("language must not be empty".into());
        }
        Some(language) => Some(language.clone()),
        None => contract.default_language.map(str::to_owned),
    };
    if extractor.cache_key.is_some() && backend != Backend::Command {
        return Err("cache_key requires the command backend".into());
    }
    Ok(Resolved {
        cache_key: extractor.cache_key,
        #[cfg(not(target_arch = "wasm32"))]
        component_ocr: None,
        backend,
        executable,
        timeout: std::time::Duration::from_secs(seconds),
        output_limit,
        language,
    })
}

/// A bare name stays a `PATH` lookup; any path resolves against the
/// configuration directory.
fn resolve_command(command: &Path, root: &Path) -> PathBuf {
    if command.components().count() == 1 && !command.is_absolute() {
        command.to_path_buf()
    } else {
        root.join(command)
    }
}

impl Extractors {
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn install_ocr(&mut self, ocr: crate::plugins::ComponentOcr) -> Result<(), String> {
        let resolved = self
            .entries
            .get_mut("image-ocr")
            .ok_or("missing image-ocr route")?;
        resolved.backend = Backend::Component;
        resolved.executable = None;
        resolved.component_ocr = Some(ocr);
        Ok(())
    }

    /// The extractor for a derivation, if one is configured.
    #[must_use]
    pub fn get(&self, derivation: &str) -> Option<&Resolved> {
        self.entries.get(derivation)
    }

    /// Why a derivation has no extractor to run, or `None` when it has one.
    #[must_use]
    pub fn unavailable(&self, derivation: &str) -> Option<String> {
        if self.entries.contains_key(derivation) {
            return None;
        }
        Some(
            self.blocked
                .get(derivation)
                .cloned()
                .unwrap_or_else(|| format!("no extractor is configured for {derivation}")),
        )
    }

    /// Configured derivations and their extractors, in name order.
    pub fn iter(&self) -> impl Iterator<Item = (&'static str, &Resolved)> {
        self.entries
            .iter()
            .map(|(name, resolved)| (*name, resolved))
    }
}

impl Resolved {
    /// The executable when configuration names a path rather than a name
    /// looked up on `PATH`, for hosts that watch project files.
    #[must_use]
    pub fn path(&self) -> Option<&Path> {
        self.executable
            .as_deref()
            .filter(|path| path.components().count() != 1 || path.is_absolute())
    }

    /// The settings that can change extracted content. A program named by path
    /// counts by its bytes and one from `PATH` by its name, so accepted findings
    /// carry over between machines.
    pub(crate) fn identity(&self) -> serde_json::Value {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(ocr) = &self.component_ocr {
            return ocr.identity();
        }
        let program = match (self.path(), &self.executable) {
            // A missing or unreadable file fails its extraction, so it needs
            // only an identity that no working program has.
            (Some(path), _) => serde_json::json!({
                "digest": std::fs::read(path)
                    .ok()
                    .map(|bytes| crate::artifacts::evidence::Snapshot::new(&bytes)),
            }),
            (None, Some(name)) => serde_json::json!({"name": name}),
            (None, None) => serde_json::Value::Null,
        };
        serde_json::json!({
            "backend": self.backend,
            "program": program,
            "cache_key": self.cache_key,
            "output_limit": self.output_limit,
            "language": self.language,
        })
    }

    /// The executable's file, looking bare names up on `PATH`, for hosts that
    /// digest or watch it.
    ///
    /// # Errors
    /// Reports a bare name that no `PATH` directory holds.
    pub fn executable_file(&self) -> Result<Option<PathBuf>, String> {
        let Some(executable) = &self.executable else {
            return Ok(None);
        };
        if executable.components().count() != 1 || executable.is_absolute() {
            return Ok(Some(executable.clone()));
        }
        // Match the OS's own search: Windows tries each PATHEXT suffix, and
        // Unix skips files without an execute bit.
        let suffixes: Vec<std::ffi::OsString> = if cfg!(windows) {
            std::iter::once(std::ffi::OsString::new())
                .chain(
                    std::env::var_os("PATHEXT")
                        .unwrap_or_else(|| ".EXE;.CMD;.BAT;.COM".into())
                        .to_string_lossy()
                        .split(';')
                        .filter(|suffix| !suffix.is_empty())
                        .map(Into::into),
                )
                .collect()
        } else {
            vec![std::ffi::OsString::new()]
        };
        std::env::var_os("PATH")
            .iter()
            .flat_map(std::env::split_paths)
            .flat_map(|directory| {
                suffixes.iter().map(move |suffix| {
                    let mut name = executable.as_os_str().to_owned();
                    name.push(suffix);
                    directory.join(name)
                })
            })
            .find(|candidate| runnable(candidate))
            .map(Some)
            .ok_or_else(|| format!("{} was not found on PATH", executable.display()))
    }
}

#[cfg(unix)]
pub(crate) fn runnable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    path.metadata()
        .is_ok_and(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
pub(crate) fn runnable(path: &Path) -> bool {
    path.is_file()
}

#[cfg(not(target_arch = "wasm32"))]
mod backends {
    use super::{Backend, Extractors, Resolved};
    use crate::{
        cancellation::Cancellation,
        formats::{Derivation, Format},
        image_extraction::{self, ImageExtractor},
        ocr::OcrBackend,
    };

    impl Extractors {
        fn require(&self, derivation: &str) -> Result<&Resolved, String> {
            self.get(derivation)
                .ok_or_else(|| self.unavailable(derivation).unwrap_or_default())
        }

        fn command_step(
            &self,
            step: &'static str,
            resolved: &Resolved,
            cancel: &Cancellation,
        ) -> Option<crate::view_cache::CommandStep> {
            self.views
                .as_ref()
                .map(|cache| crate::view_cache::CommandStep {
                    cache: cache.clone(),
                    step,
                    resolved: resolved.clone(),
                    cancel: cancel.clone(),
                })
        }

        /// The `pdf-text` backend, bounded by `limit` as well as its own setting.
        ///
        /// # Errors
        /// Reports a derivation without an extractor.
        pub fn pdf_text(
            &self,
            cancel: &Cancellation,
            limit: Option<u64>,
        ) -> Result<crate::pdf_text::Poppler, String> {
            let resolved = self.require("pdf-text")?;
            let backend = crate::pdf_text::Poppler::new(executable(resolved)?)
                .with_timeout(resolved.timeout)
                .with_cancellation(cancel.clone());
            Ok(match bound(resolved.output_limit, limit) {
                Some(limit) => backend.with_output_limit(limit),
                None => backend,
            })
        }

        /// The backend for an image derivation: embedded images or rendered pages.
        ///
        /// # Errors
        /// Reports a derivation without an extractor or one that yields no images.
        pub fn images(
            &self,
            derivation: &Derivation,
            cancel: &Cancellation,
        ) -> Result<Box<dyn ImageExtractor + Send + Sync>, String> {
            let resolved = self.require(derivation.name)?;
            let timeout = resolved.timeout;
            Ok(match (derivation.name, resolved.backend) {
                (_, Backend::Command) => {
                    let mut command = image_extraction::CommandBackend::new(executable(resolved)?)
                        .with_timeout(timeout)
                        .with_cancellation(cancel.clone());
                    command.step = self.command_step(derivation.name, resolved, cancel);
                    Box::new(command)
                }
                ("pdf-embedded-images", Backend::Poppler) => Box::new(
                    image_extraction::Poppler::new(executable(resolved)?)
                        .with_timeout(timeout)
                        .with_cancellation(cancel.clone()),
                ),
                ("pdf-rendered-pages", Backend::Poppler) => Box::new(
                    image_extraction::PdfPages::new(executable(resolved)?)
                        .with_timeout(timeout)
                        .with_cancellation(cancel.clone()),
                ),
                ("docx-embedded-images", Backend::Builtin) => Box::new(image_extraction::Docx),
                (name, backend) => {
                    return Err(format!("{name} has no {} image backend", backend.name()));
                }
            })
        }

        /// The `image-ocr` backend and the language it recognizes.
        ///
        /// # Errors
        /// Reports a derivation without an extractor.
        pub fn ocr(
            &self,
            cancel: &Cancellation,
        ) -> Result<(Box<dyn OcrBackend + Send + Sync>, String), String> {
            let resolved = self.require("image-ocr")?;
            if let Some(ocr) = &resolved.component_ocr {
                let backend = ocr.backend(self.views.clone(), cancel);
                let backend = if self.views.is_some() {
                    backend
                } else {
                    self.observe_ocr(backend, "bypass")
                };
                return Ok((backend, "eng".into()));
            }
            let language = resolved.language.clone().unwrap_or_else(|| "eng".into());
            let executable = executable(resolved)?;
            if resolved.backend == Backend::Command {
                let mut command = crate::ocr::CommandBackend::new(executable)
                    .with_timeout(resolved.timeout)
                    .with_cancellation(cancel.clone());
                command.step = self.command_step("image-ocr", resolved, cancel);
                let backend: Box<dyn OcrBackend + Send + Sync> = if command.step.is_some() {
                    Box::new(command)
                } else {
                    self.observe_ocr(Box::new(command), "bypass")
                };
                return Ok((backend, language));
            }
            let backend = Box::new(
                crate::ocr::Tesseract::new(executable)
                    .with_timeout(resolved.timeout)
                    .with_cancellation(cancel.clone()),
            );
            if let Some(cache) = &self.views
                && let Some(settings) = crate::view_cache::settings("image-ocr", resolved)
            {
                return Ok((
                    Box::new(crate::view_cache::CachedOcr {
                        cache: cache.clone(),
                        settings,
                        backend,
                    }),
                    language,
                ));
            }
            Ok((
                self.observe_ocr(
                    backend,
                    if self.views.is_some() {
                        "unsupported"
                    } else {
                        "bypass"
                    },
                ),
                language,
            ))
        }

        fn observe_ocr(
            &self,
            backend: Box<dyn OcrBackend + Send + Sync>,
            outcome: &'static str,
        ) -> Box<dyn OcrBackend + Send + Sync> {
            if let Some(d) = &self.diagnostics {
                Box::new(crate::view_cache::UncachedOcr {
                    diagnostics: d.clone(),
                    backend,
                    outcome,
                })
            } else {
                backend
            }
        }

        /// The `docx-text` backend, bounded by `limit` as well as its own setting.
        ///
        /// # Errors
        /// Reports a derivation without an extractor.
        pub fn docx_text(&self, limit: Option<u64>) -> Result<crate::docx::Xberg, String> {
            let resolved = self.require("docx-text")?;
            let backend =
                crate::docx::Xberg::new(executable(resolved)?).with_timeout(resolved.timeout);
            Ok(match bound(resolved.output_limit, limit) {
                Some(limit) => backend.with_output_limit(limit),
                None => backend,
            })
        }

        pub(crate) fn transcribe(
            &self,
            bytes: &[u8],
            allowance: Option<u64>,
            cancel: &Cancellation,
        ) -> Result<(crate::artifacts::audio::Document, String), String> {
            let step = "audio-transcript";
            let (provider, language, limit) = self.transcripts(allowance)?;
            let build = || provider.capture(bytes, language.as_deref(), limit, cancel);
            let resolved = self.require(step)?;
            let result = if let Some(command) = self.command_step(step, resolved, cancel) {
                let args = language.as_deref().map(|language| ["--language", language]);
                command.run(
                    args.as_ref().map_or(&[], |args| args.as_slice()),
                    bytes,
                    build,
                    |output| {
                        if output.len() as u64 > limit {
                            return None;
                        }
                        crate::audio::CommandTranscriptProvider::decode(bytes, output).ok()
                    },
                    crate::artifacts::audio::Document::coverage_complete,
                )?
            } else {
                if let Some(d) = &self.diagnostics {
                    d.view(step, "bypass", bytes, serde_json::Value::Null);
                }
                build()?
            };
            Ok((result.value, result.stdout))
        }

        /// The `audio-transcript` backend, its language, and its output bound:
        /// the tighter of the configured bound and `limit`, or 64 MiB when
        /// neither is set.
        ///
        /// # Errors
        /// Reports a derivation without an extractor.
        pub fn transcripts(
            &self,
            limit: Option<u64>,
        ) -> Result<(crate::audio::CommandTranscriptProvider, Option<String>, u64), String>
        {
            let resolved = self.require("audio-transcript")?;
            Ok((
                crate::audio::CommandTranscriptProvider::new(executable(resolved)?)
                    .with_timeout(resolved.timeout),
                resolved.language.clone(),
                bound(resolved.output_limit, limit).unwrap_or(64 * 1_048_576),
            ))
        }
    }

    /// The tighter of a configured bound and a host's allowance.
    fn bound(own: Option<u64>, host: Option<u64>) -> Option<u64> {
        match (own, host) {
            (Some(own), Some(host)) => Some(own.min(host)),
            (own, host) => own.or(host),
        }
    }

    fn executable(resolved: &Resolved) -> Result<std::path::PathBuf, String> {
        resolved
            .executable
            .clone()
            .ok_or_else(|| "this backend runs no executable".into())
    }

    /// The container format an image derivation reads.
    pub(crate) fn container(derivation: &Derivation) -> Result<image_extraction::Format, String> {
        match derivation.from {
            Format::Pdf => Ok(image_extraction::Format::Pdf),
            Format::Docx => Ok(image_extraction::Format::Docx),
            other => Err(format!("{} input has no images to extract", other.name())),
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) use backends::container;

/// Check that a rule's `derivations` list names built-in edges, and return
/// them sorted so list order never changes a rule's evaluation identity.
///
/// # Errors
/// Names the first unknown or repeated derivation.
pub fn validate_names(names: &[String]) -> Result<Vec<&'static str>, String> {
    let mut valid = names
        .iter()
        .map(|name| {
            crate::formats::derivation(name)
                .map(|derivation: &Derivation| derivation.name)
                .ok_or_else(|| {
                    let known: Vec<_> = DERIVATIONS.iter().map(|d| d.name).collect();
                    format!(
                        "unknown derivation {name}; expected one of {}",
                        known.join(", ")
                    )
                })
        })
        .collect::<Result<Vec<_>, _>>()?;
    valid.sort_unstable();
    if let Some(&[repeated, _]) = valid
        .windows(2)
        .find(|pair| matches!(pair, [first, second] if first == second))
    {
        return Err(format!("derivation {repeated} is listed twice"));
    }
    Ok(valid)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(json: serde_json::Value) -> ExtractorConfig {
        serde_json::from_value(json).unwrap_or_default()
    }

    #[test]
    fn every_derivation_has_one_contract() {
        for derivation in DERIVATIONS {
            assert_eq!(
                CONTRACTS
                    .iter()
                    .filter(|contract| contract.derivation == derivation.name)
                    .count(),
                1,
                "{}",
                derivation.name
            );
        }
        assert_eq!(CONTRACTS.len(), DERIVATIONS.len());
    }

    #[test]
    fn identity_digests_programs_named_by_path_only() -> Result<(), String> {
        let root = tempfile::tempdir().map_err(|error| error.to_string())?;
        let identity = |command: &str, timeout: u64| {
            config(serde_json::json!({"audio-transcript": {
                "backend": "command", "command": command, "timeout_seconds": timeout
            }}))
            .resolve(root.path(), ConfiguredPrograms::Allowed)
            .map(|extractors| extractors.get("audio-transcript").map(Resolved::identity))
        };
        let write = |content: &str| {
            std::fs::write(root.path().join("transcribe"), content)
                .map_err(|error| error.to_string())
        };
        write("first")?;
        let first = identity("./transcribe", 10)?;
        assert_eq!(first, identity("./transcribe", 20)?);
        write("second")?;
        assert_ne!(first, identity("./transcribe", 10)?);
        let named = identity("transcribe", 10)?.unwrap_or_default();
        assert_eq!(named["program"], serde_json::json!({"name": "transcribe"}));
        Ok(())
    }

    #[test]
    fn defaults_cover_poppler_tesseract_and_docx_media() -> Result<(), String> {
        let extractors = ExtractorConfig::default()
            .resolve(Path::new("/project"), ConfiguredPrograms::Allowed)?;
        let names: Vec<_> = extractors.iter().map(|(name, _)| name).collect();
        assert_eq!(
            names,
            [
                "docx-embedded-images",
                "image-ocr",
                "pdf-embedded-images",
                "pdf-rendered-pages",
                "pdf-text"
            ]
        );
        let ocr = extractors.get("image-ocr").ok_or("missing OCR")?;
        assert_eq!(ocr.executable.as_deref(), Some(Path::new("tesseract")));
        assert_eq!(ocr.language.as_deref(), Some("eng"));
        Ok(())
    }

    #[test]
    fn entries_replace_or_disable_defaults() -> Result<(), String> {
        let extractors = config(serde_json::json!({
            "pdf-text": null,
            "docx-text": {"backend": "xberg", "command": "tools/xberg", "output_limit_mib": 8},
            "image-ocr": {"backend": "command", "command": "/opt/ocr", "language": "fra", "timeout_seconds": 5},
        }))
        .resolve(Path::new("/project"), ConfiguredPrograms::Allowed)?;
        assert!(extractors.get("pdf-text").is_none());
        let docx = extractors.get("docx-text").ok_or("missing DOCX text")?;
        assert_eq!(
            docx.executable.as_deref(),
            Some(Path::new("/project/tools/xberg"))
        );
        assert_eq!(docx.output_limit, Some(8 * 1_048_576));
        let ocr = extractors.get("image-ocr").ok_or("missing OCR")?;
        assert_eq!(ocr.backend, Backend::Command);
        assert_eq!(ocr.language.as_deref(), Some("fra"));
        assert_eq!(ocr.timeout, std::time::Duration::from_secs(5));
        Ok(())
    }

    #[test]
    fn blocked_hosts_keep_only_programs_the_configuration_did_not_name() -> Result<(), String> {
        let declared = config(serde_json::json!({
            "pdf-text": {"backend": "poppler", "command": "pdftotext"},
            "docx-text": {"backend": "xberg"},
            "image-ocr": {"backend": "command", "command": "./ocr.sh"},
            "pdf-rendered-pages": null,
        }));
        let root = Path::new("/project");
        let extractors = declared.resolve(root, ConfiguredPrograms::Blocked { hint: "ask" })?;
        let names: Vec<_> = extractors.iter().map(|(name, _)| name).collect();
        assert_eq!(
            names,
            ["docx-embedded-images", "docx-text", "pdf-embedded-images"]
        );
        // A bare name is still the configuration's choice of program.
        for name in ["pdf-text", "image-ocr"] {
            assert!(extractors.get(name).is_none());
            assert_eq!(
                extractors.unavailable(name),
                Some(format!(
                    "extractors.{name} names a program, which isn't run here; ask"
                ))
            );
        }
        assert_eq!(
            extractors.unavailable("pdf-rendered-pages").as_deref(),
            Some("no extractor is configured for pdf-rendered-pages")
        );
        assert_eq!(extractors.unavailable("docx-text"), None);
        // Blocking doesn't hide an invalid entry.
        assert!(
            config(serde_json::json!({"pdf-text": {"backend": "tesseract", "command": "x"}}))
                .resolve(root, ConfiguredPrograms::Blocked { hint: "ask" })
                .is_err()
        );
        Ok(())
    }

    #[test]
    fn invalid_entries_name_the_derivation() {
        for (json, expected) in [
            (
                serde_json::json!({"pdf-txt": {"backend": "poppler"}}),
                "extractors.pdf-txt: unknown derivation",
            ),
            (
                serde_json::json!({"pdf-text": {"backend": "tesseract"}}),
                "extractors.pdf-text: backend tesseract is not supported",
            ),
            (
                serde_json::json!({"audio-transcript": {"backend": "command"}}),
                "extractors.audio-transcript: the command backend requires a command",
            ),
            (
                serde_json::json!({"docx-embedded-images": {"backend": "builtin", "command": "x"}}),
                "extractors.docx-embedded-images: the builtin backend takes no command",
            ),
            (
                serde_json::json!({"pdf-text": {"backend": "poppler", "language": "eng"}}),
                "extractors.pdf-text: language applies only",
            ),
            (
                serde_json::json!({"pdf-rendered-pages": {"backend": "poppler", "output_limit_mib": 1}}),
                "extractors.pdf-rendered-pages: output_limit_mib applies only",
            ),
            (
                serde_json::json!({"pdf-text": {"backend": "poppler", "timeout_seconds": 0}}),
                "extractors.pdf-text: timeout_seconds must be",
            ),
        ] {
            let error = config(json)
                .resolve(Path::new("/project"), ConfiguredPrograms::Allowed)
                .err()
                .unwrap_or_default();
            assert!(error.starts_with(expected), "{error}");
        }
    }

    #[test]
    fn rule_derivations_must_be_known() {
        assert_eq!(
            validate_names(&["pdf-rendered-pages".into()]),
            Ok(vec!["pdf-rendered-pages"])
        );
        assert!(
            validate_names(&["pages".into()])
                .err()
                .unwrap_or_default()
                .starts_with("unknown derivation pages")
        );
        assert_eq!(
            validate_names(&["pdf-rendered-pages".into(), "pdf-embedded-images".into()]),
            Ok(vec!["pdf-embedded-images", "pdf-rendered-pages"])
        );
        assert_eq!(
            validate_names(&["pdf-text".into(), "pdf-text".into()]),
            Err("derivation pdf-text is listed twice".into())
        );
    }
}
