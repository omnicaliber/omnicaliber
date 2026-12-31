//! Declared implementation identities and filesystem invalidation scope.
use super::{Cancellation, Host, Worker};
use crate::config::{
    Config, RuleConfig,
    plugins::{Rule, Selection},
};
use crate::execution::{Identities, identity::digest};
use crate::formats::Format;
use crate::rule_id::RuleId;
use crate::rule_services::{RuleService, RuleServices};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

pub(super) type CommandFiles = std::sync::Mutex<BTreeMap<String, BTreeSet<PathBuf>>>;

/// Files in the worker part of a rule's baseline identity.
pub struct WorkerDependencies {
    /// Command paths seen while identifying this plugin during the run.
    pub command: BTreeSet<PathBuf>,
    /// Helpers selected by the same declaration policy as the baseline.
    pub helpers: BTreeSet<PathBuf>,
    /// The rule left its list empty, so every export's declarations count.
    pub fallback: bool,
}

impl Host {
    /// Retain command file names during identity capture for later inspection.
    #[must_use]
    pub fn with_dependency_report(mut self) -> Self {
        self.commands = Some(CommandFiles::default());
        self
    }

    pub(crate) const fn inspecting_dependencies(&self) -> bool {
        self.commands.is_some()
    }

    /// Inspect a worker without probing the filesystem again.
    #[must_use]
    pub fn worker_dependencies(&self, id: &str) -> Option<WorkerDependencies> {
        let worker = self.plugins.rule_worker(id).ok()?;
        let rule = self.rule_definition(id).ok()?;
        let command = self
            .commands
            .as_ref()?
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&worker.manifest.id)
            .cloned()
            .unwrap_or_default();
        let dependencies = WorkerDependencies {
            command,
            helpers: worker
                .declared_files(Some(rule))
                .into_iter()
                .map(|name| worker.directory.join(name))
                .collect(),
            fallback: rule.implementation_files.is_empty(),
        };
        #[cfg(not(target_arch = "wasm32"))]
        {
            let mut dependencies = dependencies;
            for (_, view) in self.bound_views(id) {
                let provider = self.worker_dependencies(&view.binding.provider)?;
                dependencies.command.extend(provider.command);
                dependencies.helpers.extend(provider.helpers);
                dependencies.fallback |= provider.fallback;
            }
            Some(dependencies)
        }
        #[cfg(target_arch = "wasm32")]
        Some(dependencies)
    }

    /// Revision of the programs each rule runs for this file, for comparison
    /// within one run. It covers programs found on `PATH`, unlike
    /// [`Self::evaluation_identities`]. Declared inputs compare their own
    /// producers while they're prepared.
    pub(crate) fn implementation_revisions(
        &self,
        path: &Path,
        config: &Config,
        cancellation: &Cancellation,
    ) -> BTreeMap<String, Result<String, String>> {
        // Share the revision when rules declare the same files and adapter.
        let mut known = BTreeMap::new();
        config
            .rules
            .keys()
            .map(|id| {
                let revision = self.rule_definition(id).and_then(|rule| {
                    let worker = self.plugins.rule_worker(id)?;
                    let uses_adapter = rule
                        .document()
                        .is_some_and(|inputs| inputs.prose || inputs.comment_spans);
                    known
                        .entry((
                            &worker.manifest.id,
                            uses_adapter,
                            &rule.implementation_files,
                        ))
                        .or_insert_with(|| {
                            let mut files = worker.rule_files(Some(rule))?;
                            if uses_adapter {
                                files.extend(self.adapter_implementation_files(path)?);
                            }
                            fingerprint(&files, &self.root, cancellation, &self.digests)
                        })
                        .clone()
                });
                (id.clone(), revision)
            })
            .collect()
    }

    /// What each worker rule's judgments on this file depend on, for baseline matching.
    /// A program named by path counts by its bytes and one from `PATH` by its
    /// name, so accepted findings carry over between machines.
    pub(crate) fn evaluation_identities(
        &self,
        path: &Path,
        config: &Config,
        cancellation: &Cancellation,
    ) -> Result<Identities, String> {
        let mut identities = Identities::new();
        let mut plugins = BTreeMap::new();
        for (id, settings) in &config.rules {
            let facts = self.worker_rule_facts(path, id, settings, &mut plugins, cancellation)?;
            identities.insert(RuleId::new(id)?, digest("worker-rule-v1", &facts));
        }
        Ok(identities)
    }

    fn worker_rule_facts(
        &self,
        path: &Path,
        id: &str,
        settings: &RuleConfig,
        plugins: &mut BTreeMap<String, Value>,
        cancellation: &Cancellation,
    ) -> Result<Value, String> {
        let worker = self.plugins.rule_worker(id)?;
        let plugin = plugins
            .entry(worker.manifest.id.clone())
            .or_insert_with(|| self.plugin_facts(worker, cancellation));
        let rule = self.rule_definition(id)?;
        let document = rule.document();
        let mut facts = json!({
            "plugin": plugin,
            "rule": id,
            "manifest": rule,
            "options": settings.effective_options(),
        });
        self.record_implementation(&mut facts, worker, Some(rule), cancellation);
        // Planning chooses inputs from every configured source, and the choice
        // isn't known until the worker runs.
        let planned = rule.requires == ["omnicaliber/plan-inputs@1"];
        let inputs = if planned || document.is_some() {
            BTreeMap::new()
        } else {
            self.plugins
                .resolve_inputs(id, settings.projections.as_ref())?
        };
        let roles: BTreeSet<&str> = if planned {
            self.settings().sources.keys().map(String::as_str).collect()
        } else {
            inputs
                .values()
                .map(|input| input.source.as_str())
                .filter(|role| *role != "primary")
                .collect()
        };
        let sources: BTreeMap<_, _> = roles
            .iter()
            .filter_map(|role| Some((*role, self.settings().sources.get(*role)?)))
            .collect();
        let mut producers = BTreeMap::new();
        if document.is_some() {
            // The request names the file, so the rule can judge its name.
            facts["path"] = json!(self.wire_path(path)?);
        }
        if document.is_some_and(|inputs| inputs.comment_spans) {
            producers.insert(
                "comment_spans".to_owned(),
                self.producer_facts(path, "omnicaliber/code-comments@1", cancellation)?,
            );
        }
        if document.is_some_and(|inputs| inputs.prose) {
            producers.insert(
                "prose".to_owned(),
                self.producer_facts(path, "prose", cancellation)?,
            );
        }
        for (name, input) in &inputs {
            let source = self.source_path(path, &input.source)?;
            let producer = self.producer_facts(&source, &input.capability, cancellation)?;
            producers.insert(name.clone(), producer);
        }
        if planned {
            for role in std::iter::once("primary").chain(roles.iter().copied()) {
                let source = self.source_path(path, role)?;
                for capability in [
                    "omnicaliber/code-comments@1",
                    "omnicaliber/code-dependencies@1",
                    "omnicaliber/code-diagnostics@1",
                    "omnicaliber/mapped-prose@1",
                ] {
                    let producer = self.producer_facts(&source, capability, cancellation)?;
                    producers.insert(format!("{role}:{capability}"), producer);
                }
            }
        }
        producers.retain(|_, producer| !producer.is_null());
        facts["inputs"] = json!(inputs);
        facts["sources"] = json!(sources);
        facts["producers"] = json!(producers);
        if planned || inputs.values().any(|input| input.graph.is_some()) {
            facts["relationships"] = json!(self.settings().relationship_declarations);
        }
        if RuleServices::of_worker(&rule.services)?.contains(RuleService::DecisionModel)
            && let Some(models) = &self.models
        {
            facts["model"] = models.provider.identity(false);
        }
        Ok(facts)
    }

    /// Settings that change what the reader supplies for this capability.
    fn producer_facts(
        &self,
        path: &Path,
        capability: &str,
        cancellation: &Cancellation,
    ) -> Result<Value, String> {
        if capability == "prose"
            && matches!(
                Format::from_extension(&self.extension(path)),
                Some(Format::Markdown | Format::Mdx)
            )
        {
            let fields = self.front_matter_fields(path)?;
            if !fields.is_empty() {
                return Ok(json!({"front_matter_fields": fields}));
            }
        }
        let selection = match capability {
            "omnicaliber/code-dependencies@1" | "omnicaliber/code-diagnostics@1" => {
                self.settings().adapters.get(capability)
            }
            "prose" | "omnicaliber/code-comments@1" | "omnicaliber/declarations@1" => {
                self.settings().formats.get(&self.extension(path))
            }
            "omnicaliber/mapped-prose@1" => {
                return Ok(Format::from_extension(&self.extension(path))
                    .and_then(Format::text_derivation)
                    .and_then(|derivation| self.extractors.get(derivation.name))
                    .map_or(Value::Null, crate::extractors::Resolved::identity));
            }
            _ => None,
        };
        selection.map_or(Ok(Value::Null), |selection| {
            self.adapter_facts(selection, cancellation)
        })
    }

    pub(super) fn adapter_facts(
        &self,
        selection: &Selection,
        cancellation: &Cancellation,
    ) -> Result<Value, String> {
        let worker = self.plugins.adapter_worker(&selection.id)?;
        let mut facts = json!({
            "plugin": self.plugin_facts(worker, cancellation),
            "adapter": selection.id,
            "manifest": worker.manifest.adapters[super::local_name(&selection.id)?],
            "options": selection.options,
        });
        self.record_implementation(&mut facts, worker, None, cancellation);
        Ok(facts)
    }

    pub(super) fn record_implementation(
        &self,
        facts: &mut Value,
        worker: &Worker,
        rule: Option<&Rule>,
        cancellation: &Cancellation,
    ) {
        // Use manifest paths so the baseline travels between checkouts.
        // The revision check reports any unreadable files as rule failures.
        let files: BTreeMap<_, _> = worker
            .declared_files(rule)
            .into_iter()
            .map(|name| {
                (
                    name,
                    self.digests
                        .digest(&worker.directory.join(name), cancellation)
                        .ok(),
                )
            })
            .collect();
        if !files.is_empty() {
            facts["implementation_files"] = json!(files);
        }
    }

    /// A plugin's version and command, without its other rules or adapters.
    pub(super) fn plugin_facts(&self, worker: &Worker, cancellation: &Cancellation) -> Value {
        let paths = worker.files_named_by_path();
        if let Some(commands) = &self.commands {
            commands
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .entry(worker.manifest.id.clone())
                .or_default()
                .extend(paths.iter().cloned());
        }
        let launcher = worker.python_launcher();
        let digests: Vec<_> = paths
            .iter()
            // An unreadable program fails its rules in the run's own comparison.
            .map(|file| {
                let raw = self.digests.digest(file, cancellation).ok()?;
                Some(if launcher.as_ref() == Some(file) {
                    self.digests.script(file, raw)
                } else {
                    raw
                })
            })
            .collect();
        let mut facts = json!({
            "id": worker.manifest.id,
            "version": worker.manifest.version,
            "protocol": worker.manifest.protocol,
            "command": worker.manifest.command,
            "digests": digests,
        });
        if let Some(digest) = &worker.manifest.component_digest {
            facts["component"] = json!(digest);
        }
        facts
    }

    pub(crate) fn input_implementation_revision(
        &self,
        path: &Path,
        capability: &str,
        cancellation: &Cancellation,
    ) -> Result<String, String> {
        let files = if matches!(
            capability,
            "omnicaliber/code-dependencies@1" | "omnicaliber/code-diagnostics@1"
        ) {
            let selection = self
                .settings()
                .adapters
                .get(capability)
                .ok_or("missing dependency extractor")?;
            self.plugins
                .adapter_worker(&selection.id)?
                .implementation_files()?
        } else if matches!(
            capability,
            "omnicaliber/code-comments@1" | "omnicaliber/declarations@1"
        ) {
            self.adapter_implementation_files(path)?
        } else if capability == "omnicaliber/mapped-prose@1" {
            let format = self.format(path)?;
            Format::from_extension(&format)
                .and_then(Format::text_derivation)
                .and_then(|derivation| self.extractors.get(derivation.name))
                .map(crate::extractors::Resolved::executable_file)
                .transpose()?
                .flatten()
                .into_iter()
                .collect()
        } else {
            BTreeSet::new()
        };
        fingerprint(&files, &self.root, cancellation, &self.digests)
    }
    fn adapter_implementation_files(&self, path: &Path) -> Result<BTreeSet<PathBuf>, String> {
        match self.settings().formats.get(&self.extension(path)) {
            Some(selection) => self
                .plugins
                .adapter_worker(&selection.id)?
                .implementation_files(),
            None => Ok(BTreeSet::new()),
        }
    }
    /// Files that a check can depend on because the configuration names them:
    /// `sources`, extractor programs, and each plugin's program and scripts. A
    /// plugin can also read files that nothing declares.
    #[must_use]
    #[cfg(not(target_arch = "wasm32"))]
    pub fn observed_files(&self) -> Vec<PathBuf> {
        let mut paths = BTreeSet::new();
        paths.extend(
            self.extractors
                .iter()
                .filter_map(|(_, extractor)| extractor.path().map(std::path::Path::to_path_buf)),
        );
        paths.extend(
            self.settings()
                .sources
                .values()
                .map(|path| self.root.join(path)),
        );
        // A program that isn't installed has no file to observe.
        paths.extend(
            self.plugins
                .workers
                .values()
                .filter_map(|worker| worker.implementation_files().ok())
                .flatten(),
        );
        // Observe the target as well as the logical path when a dependency is a symlink.
        let targets: Vec<_> = paths
            .iter()
            .filter_map(|path| std::fs::canonicalize(path).ok())
            .collect();
        paths.extend(targets);
        paths.into_iter().collect()
    }
}

// Only the SDK pin in leading Python script metadata can vary. Check the
// original digest before using a second read, and keep large programs opaque.
pub(super) fn script_identity(path: &Path, raw: &str) -> Option<String> {
    use crate::artifacts::evidence::Snapshot;
    use std::io::Read as _;
    let mut source = String::new();
    std::fs::File::open(path)
        .ok()?
        .take(1024 * 1024)
        .read_to_string(&mut source)
        .ok()?;
    if Snapshot::new(source.as_bytes()).digest() != raw {
        return None;
    }
    let normalized = without_sdk_pin(&source)?;
    Some(format!(
        "python-sdk-v1:{}",
        Snapshot::new(normalized.as_bytes()).digest()
    ))
}

fn without_sdk_pin(source: &str) -> Option<String> {
    let mut offset = 0;
    let mut lines = source.split_inclusive('\n');
    loop {
        let line = lines.next()?;
        offset += line.len();
        let line = line.trim_end_matches(['\r', '\n']);
        if line == "# /// script" {
            break;
        }
        if !line.is_empty() && !line.starts_with('#') {
            return None;
        }
    }
    let mut metadata = String::new();
    loop {
        let line = lines.next()?;
        if line.trim_end_matches(['\r', '\n']) == "# ///" {
            break;
        }
        if !line.starts_with("# ") && line.trim_end_matches(['\r', '\n']) != "#" {
            return None;
        }
        // Replace the comment marker with a space to preserve byte offsets.
        metadata.push(' ');
        metadata.push_str(line.strip_prefix('#')?);
    }
    if lines.any(|line| line.trim_end_matches(['\r', '\n']) == "# /// script") {
        return None;
    }
    let document = toml_edit::Document::parse(metadata.as_str()).ok()?;
    for dependency in document.get("dependencies")?.as_array()? {
        let Some(version) = dependency.as_str()?.strip_prefix("omnicaliber-worker==") else {
            continue;
        };
        let mut parts = version.split('.');
        if parts.clone().count() != 3
            || !parts.all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
        {
            return None;
        }
        let span = dependency.span()?;
        let literal = metadata.get(span.clone())?;
        let start = offset + span.start + literal.find(version)?;
        let mut result = source.to_owned();
        result.replace_range(start..start + version.len(), "<sdk>");
        return Some(result);
    }
    None
}

pub(super) fn fingerprint(
    files: &BTreeSet<PathBuf>,
    root: &std::path::Path,
    cancellation: &Cancellation,
    digests: &super::digests::Digests,
) -> Result<String, String> {
    let identities: Vec<_> = files
        .iter()
        .map(|path| {
            let identity = digests.digest(path, cancellation).map_err(|error| {
                format!("cannot identify implementation {}: {error}", path.display())
            })?;
            let logical = path.strip_prefix(root).unwrap_or(path).to_path_buf();
            Ok((logical, identity))
        })
        .collect::<Result<_, String>>()?;
    Ok(
        crate::artifacts::evidence::Snapshot::new(format!("{identities:?}").as_bytes())
            .digest()
            .into(),
    )
}

impl Worker {
    // A later Python file can be input data. Only recognize the executable
    // script in command forms whose argument boundaries we know.
    fn python_launcher(&self) -> Option<PathBuf> {
        let command = &self.manifest.command;
        let program = Path::new(command.first()?);
        let name = program.file_name()?.to_str()?;
        let name = name.strip_suffix(".exe").unwrap_or(name);
        let mut args = self.arguments().into_iter();
        let script = match name {
            "python" | "python3" => PathBuf::from(args.next()?),
            "uv" if args.next()? == "run" => loop {
                match args.next()?.as_str() {
                    "--no-project" | "--isolated" | "--offline" | "--locked" | "--frozen" => (),
                    "--exclude-newer-package" | "--python" | "--with" => {
                        args.next()?;
                    }
                    "--script" => break PathBuf::from(args.next()?),
                    _ => return None,
                }
            },
            _ => self.directory.join(program),
        };
        (script.extension()? == "py").then_some(script)
    }

    /// Program and script files that the command names by path, in command
    /// order. A program found on `PATH` is left out.
    fn files_named_by_path(&self) -> Vec<PathBuf> {
        let command = &self.manifest.command;
        let program = command
            .first()
            .filter(|program| program.contains('/') || program.contains('\\'))
            .map(|program| self.directory.join(program));
        program
            .into_iter()
            .chain(
                self.arguments()
                    .into_iter()
                    .map(PathBuf::from)
                    .filter(|path| path.is_file()),
            )
            .collect()
    }

    fn arguments(&self) -> Vec<String> {
        self.manifest
            .command
            .iter()
            .skip(1)
            .map(|argument| {
                argument.strip_prefix("./").map_or_else(
                    || argument.clone(),
                    |path| self.directory.join(path).to_string_lossy().into_owned(),
                )
            })
            .collect()
    }

    /// A process, an adapter or a rule without a complete declaration can
    /// depend on any file listed by any export, even a disabled rule.
    fn declared_files<'a>(&'a self, rule: Option<&'a Rule>) -> BTreeSet<&'a String> {
        if let Some(rule) = rule.filter(|rule| !rule.implementation_files.is_empty()) {
            return rule.implementation_files.iter().collect();
        }
        self.manifest
            .rules
            .values()
            .flat_map(|rule| &rule.implementation_files)
            .collect()
    }

    pub(super) fn implementation_files(&self) -> Result<BTreeSet<PathBuf>, String> {
        self.rule_files(None)
    }

    pub(super) fn rule_files(&self, rule: Option<&Rule>) -> Result<BTreeSet<PathBuf>, String> {
        if self.manifest.component_digest.is_some() {
            return Ok(BTreeSet::new());
        }
        let (executable, arguments) = self.command()?;
        let mut files = BTreeSet::from([executable]);
        files.extend(
            arguments
                .iter()
                .map(PathBuf::from)
                .filter(|path| path.is_file()),
        );
        files.extend(
            self.declared_files(rule)
                .into_iter()
                .map(|name| self.directory.join(name)),
        );
        Ok(files)
    }

    pub(super) fn command(&self) -> Result<(PathBuf, Vec<String>), String> {
        let command = &self.manifest.command;
        if command.is_empty() {
            return Err("live-page provider requires the browser host".into());
        }
        let executable = if command[0].contains('/') || command[0].contains('\\') {
            self.directory.join(&command[0])
        } else {
            std::env::var_os("PATH")
                .and_then(|path| resolve_on_path(&command[0], &path))
                .ok_or_else(|| format!("executable {:?} not found on PATH", command[0]))?
        };
        let executable = std::env::current_dir()
            .map_err(|error| error.to_string())?
            .join(executable);
        Ok((executable, self.arguments()))
    }
}

fn resolve_on_path(name: &str, search: &std::ffi::OsStr) -> Option<PathBuf> {
    std::env::split_paths(search)
        .flat_map(|directory| executable_candidates(directory.join(name)))
        .find(|path| executable_file(path))
}

fn executable_candidates(path: PathBuf) -> Vec<PathBuf> {
    #[cfg(windows)]
    if path.extension().is_none() {
        return std::env::var("PATHEXT")
            .unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into())
            .split(';')
            .filter(|extension| !extension.is_empty())
            .map(|extension| path.with_extension(extension.trim_start_matches('.')))
            .collect();
    }
    vec![path]
}

fn executable_file(path: &std::path::Path) -> bool {
    path.metadata()
        .is_ok_and(|metadata| metadata.is_file() && has_execute_bit(&metadata))
}

#[cfg(unix)]
fn has_execute_bit(metadata: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    metadata.permissions().mode() & 0o111 != 0
}

#[cfg(not(unix))]
fn has_execute_bit(_metadata: &std::fs::Metadata) -> bool {
    true
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "test fixtures")]
mod tests {
    use super::*;
    #[test]
    fn only_the_exact_worker_dependency_in_leading_metadata_is_ignored() {
        let header = "#!/usr/bin/env python3\n# /// script\n# dependencies = [\n#   'other==1.2.3',\n#   'omnicaliber-worker==1.2.3',\n# ]\n# ///\n";
        let source = format!("{header}limit = 'omnicaliber-worker==1.2.3'");
        assert_eq!(super::without_sdk_pin(&format!("{header}{source}")), None);
        let normalized = super::without_sdk_pin(&source);
        assert_eq!(
            normalized,
            Some(source.replacen("worker==1.2.3", "worker==<sdk>", 1))
        );
        assert_eq!(super::without_sdk_pin(&format!("run()\n{source}")), None);
        assert_eq!(super::without_sdk_pin(&source.replace("==", ">=")), None);
        assert_eq!(
            super::without_sdk_pin(&source.replace("# dependencies", "#dependencies")),
            None
        );
        assert_eq!(
            super::without_sdk_pin(&source.replace("script\n", "script \n")),
            None
        );
    }

    #[test]
    fn implementation_fingerprints_observe_run_cancellation() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("worker");
        std::fs::write(&path, "implementation").unwrap();
        let cancellation = Cancellation::default();
        cancellation.cancel();
        assert!(
            fingerprint(
                &BTreeSet::from([path]),
                root.path(),
                &cancellation,
                &super::super::digests::Digests::default()
            )
            .unwrap_err()
            .contains("cancelled")
        );
    }
    #[cfg(unix)]
    #[test]
    fn nonexecutable_path_shadow_is_skipped() {
        use std::os::unix::fs::PermissionsExt as _;
        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        for (root, mode) in [(first.path(), 0o600), (second.path(), 0o700)] {
            let executable = root.join("worker");
            std::fs::write(&executable, "executable").unwrap();
            std::fs::set_permissions(executable, std::fs::Permissions::from_mode(mode)).unwrap();
        }
        let search = std::env::join_paths([first.path(), second.path()]).unwrap();
        assert_eq!(
            resolve_on_path("worker", &search),
            Some(second.path().join("worker"))
        );
    }
    #[test]
    fn only_files_named_by_path_count_toward_a_baseline() {
        let root = tempfile::tempdir().unwrap();
        for file in ["run", "worker.py"] {
            std::fs::write(root.path().join(file), file).unwrap();
        }
        let worker = |command: &[&str]| Worker {
            directory: root.path().into(),
            timeout: std::time::Duration::from_secs(30),
            manifest: serde_json::from_value(
                json!({"id":"fixture","version":"1.0.0","protocol":2,"command":command}),
            )
            .unwrap(),
        };
        let files = |command: &[&str]| worker(command).files_named_by_path();
        let script = root.path().join("worker.py");
        assert_eq!(
            files(&["python3", "./worker.py"]),
            std::slice::from_ref(&script)
        );
        assert_eq!(
            worker(&["uv", "run", "--script", "./worker.py", "./policy.py"])
                .python_launcher()
                .as_ref(),
            Some(&script)
        );
        assert_eq!(worker(&["./run", "./worker.py"]).python_launcher(), None);
        let program = files(&["./run", "./worker.py"]);
        assert_eq!(program.len(), 2);
        assert_eq!(program[1], script);
    }
    #[test]
    fn operand_resolution_matches_the_executed_command() {
        let worker = Worker {
            directory: PathBuf::from("/manifest"),
            timeout: std::time::Duration::from_secs(30),
            manifest: serde_json::from_value(serde_json::json!({"id":"fixture","version":"1.0.0","protocol":2,"command":["/bin/example","./local.py","other.py","scripts/run.py","--endpoint=https://example.test"]})).unwrap(),
        };
        let (_, arguments) = worker.command().unwrap();
        assert_eq!(
            arguments[0],
            worker.directory.join("local.py").to_string_lossy()
        );
        assert_eq!(
            &arguments[1..],
            [
                "other.py",
                "scripts/run.py",
                "--endpoint=https://example.test"
            ]
        );
    }
}
