//! Compare release declarations in one configured environment at a time.
use omnicaliber_core::{
    artifacts::structured::{Document, StructuredData},
    execution::{
        Finding, RelatedLocation,
        linked_source::{Linked, LinkedFiles, MAX_LINKED_FILES, SourceFile},
        rule_executor::PreparedLinkedSource,
    },
    rule_definition::{Metadata, RuleDefinition, SourceRequirements},
    rules::CheckResult,
};
use regex::Regex;
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write,
    ops::Range,
    sync::{Arc, LazyLock},
};

const RULE: &str = "omnicaliber/version-pins";
const INSTALLER: &str = "https://github.com/omnicaliber/omnicaliber-pre-commit";

#[derive(Clone, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Options {
    /// Each group lists the checkout paths that share a release.
    #[serde(default = "default_groups")]
    groups: Vec<Vec<String>>,
    /// Verified full installer commit hashes and their numeric releases.
    #[serde(default)]
    revisions: BTreeMap<String, String>,
}

fn default_groups() -> Vec<Vec<String>> {
    vec![vec![".pre-commit-config.yaml".into()]]
}

fn project_lock(path: &str) -> bool {
    path.rsplit('/').next() == Some("uv.lock")
}

pub(crate) struct Definition;
omnicaliber_core::rule_definition!(Definition);
impl RuleDefinition for Definition {
    const SOURCE_REQUIREMENTS: SourceRequirements = SourceRequirements::Comments;
    const GUIDANCE: Option<&'static str> =
        Some("Keep the installer and worker pins in each configured group on the same release.");
    type Options = Options;
    type Prepared = PreparedLinkedSource;
    fn metadata() -> Metadata {
        Metadata {
            id: omnicaliber_core::rule_id::RuleId::from_static(RULE),
            docs: omnicaliber_core::rules::catalog::RuleDoc {
                summary: "OmniCaliber release pins in one group disagree.",
                rationale: "An update to the hook can leave a Python rule on an older worker.",
                fix: r#"Choose one release for the installer and worker. Example configuration for a hook and a Python script:
{"rules": {"omnicaliber/version-pins": {"enabled": true, "options": {"groups": [[".pre-commit-config.yaml", "rules.py"]]}}}}
For a locked script, add `rules.py.lock` to the same group. Run `uv lock --script rules.py` and then `omnicaliber check rules.py.lock`."#,
                limitations: &[
                    "By default, only the root `.pre-commit-config.yaml` participates. List each required file in `groups`. The rule checks all dependency groups in project TOML. A malformed requirement leaves the check incomplete even when the pins agree.",
                    "The check reads exact declarations and resolved worker versions in configured uv.lock and .py.lock files. It cannot establish installed versions or runtime compatibility.",
                    "For commit pins, supply verified full hashes in `revisions`. Unknown revisions and ranges leave the check incomplete.",
                ],
            },
            analysis: omnicaliber_core::rules::catalog::Analysis::LinkedSource,
            services: omnicaliber_core::rule_services::RuleServices::NONE,
            fix_safety: None,
            severity: omnicaliber_core::severity::Severity::Error,
            locality: omnicaliber_core::rules::Locality::Project,
            confidence_threshold: None,
            supports_confidence_threshold: false,
            available_in_browser: true,
            supports_comment_bodies: false,
            on_by_default: false,
            semantics: "5".into(),
        }
    }
    fn text_inputs(options: &Options) -> Vec<String> {
        options
            .groups
            .iter()
            .flatten()
            .filter(|path| project_lock(path))
            .cloned()
            .collect()
    }

    fn validate(options: &mut Options) -> Result<(), String> {
        let mut seen = BTreeSet::new();
        if options.groups.is_empty() {
            return Err("provide at least one pin group".into());
        }
        for group in &options.groups {
            if group.is_empty() || group.len() > MAX_LINKED_FILES + 1 {
                return Err("each group needs 1 to 33 files".into());
            }
            for path in group {
                if path.contains(['\\', ':', '*', '?'])
                    || path.split('/').any(|s| matches!(s, "" | "." | ".."))
                    || (!project_lock(path)
                        && ![".yaml", ".yml", ".toml", ".py", ".py.lock"]
                            .iter()
                            .any(|suffix| path.ends_with(suffix)))
                    || !seen.insert(path)
                {
                    return Err(format!(
                        "use a unique checkout-relative YAML, TOML, Python, uv.lock or .py.lock path for {path}"
                    ));
                }
            }
        }
        for (hash, version) in &options.revisions {
            if !matches!(hash.len(), 40 | 64)
                || !hash
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
                || !release(version)
            {
                return Err("map lowercase full commit hashes to X.Y.Z releases".into());
            }
        }
        Ok(())
    }
    fn prepare(options: Options) -> Result<Self::Prepared, String> {
        Ok(PreparedLinkedSource(Arc::new(
            move |file, files, suppressions| {
                let mut report = options.check(file, files);
                report
                    .findings
                    .retain(|f| !suppressions.suppressed(file.source, RULE, f.span.start));
                report
            },
        )))
    }
}

pub(super) fn release(s: &str) -> bool {
    let parts = s.split('.');
    parts.clone().count() == 3
        && parts.into_iter().all(|p| {
            !p.is_empty()
                && (p == "0" || !p.starts_with('0'))
                && p.bytes().all(|b| b.is_ascii_digit())
        })
}

struct Pin {
    version: String,
    span: Range<usize>,
    line: usize,
}

struct Pins<'a> {
    options: &'a Options,
    exact: Vec<Pin>,
    errors: Vec<String>,
}

impl Pins<'_> {
    fn add(&mut self, raw: &str, span: Range<usize>, installer: bool) {
        let version = raw.strip_prefix(['v', 'V']).unwrap_or(raw);
        let version = if release(version) {
            version
        } else if installer
            && let Some(mapped) = self.options.revisions.get(&raw.to_ascii_lowercase())
        {
            mapped
        } else {
            let reason = if installer {
                "cannot determine installer release. Map a verified full commit hash in revisions or use a release tag"
            } else {
                "expected an exact OmniCaliber dependency (==X.Y.Z)"
            };
            self.errors.push(reason.into());
            return;
        };
        self.exact.push(Pin {
            version: version.into(),
            span,
            line: 0,
        });
    }

    fn requirement(&mut self, value: &str, span: Range<usize>) {
        static NAME: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"(?i)^omnicaliber[-_.]+(worker|pre[-_.]+commit)(?:$|[^a-z0-9._-])")
                .unwrap_or_else(|error| panic!("invalid package pattern: {error}"))
        });
        let value = value.trim();
        let Some(captures) = NAME.captures(value) else {
            return;
        };
        let Some(package) = captures.get(1) else {
            return;
        };
        let rest = value[package.end()..].trim_start();
        let pin = if let Some(extras) = rest.strip_prefix('[') {
            static EXTRA: LazyLock<Regex> = LazyLock::new(|| {
                Regex::new(r"^[a-zA-Z0-9](?:[a-zA-Z0-9._-]*[a-zA-Z0-9])?$")
                    .unwrap_or_else(|error| panic!("invalid extra pattern: {error}"))
            });
            let Some((_, tail)) = extras
                .split_once(']')
                .filter(|(names, _)| names.split(',').all(|name| EXTRA.is_match(name.trim())))
            else {
                self.errors
                    .push("invalid OmniCaliber dependency extras".into());
                return;
            };
            tail.trim_start()
        } else {
            rest
        };
        if let Some(version) = pin.strip_prefix("==") {
            self.add(version.trim(), span, false);
        } else if !package.as_str().eq_ignore_ascii_case("worker")
            && let Some(url) = pin.strip_prefix('@').map(str::trim)
            && let Some((repo, rev)) = url.strip_prefix("git+").and_then(|v| v.rsplit_once('@'))
            && installer_repo(repo)
        {
            self.add(rev, span, true);
        } else {
            self.errors.push(
                "cannot compare this OmniCaliber requirement. Use an unconditional exact pin"
                    .into(),
            );
        }
    }

    fn yaml(&mut self, source: &str) -> Result<(), String> {
        let doc = Document::parse_yaml(source)?;
        let repos = doc.value()["repos"]
            .as_array()
            .ok_or("expected a repos list")?;
        for (i, repo) in repos.iter().enumerate() {
            let Some(url) = repo["repo"].as_str() else {
                self.errors.push(format!("missing repository at repos/{i}"));
                continue;
            };
            if installer_repo(url) {
                if let Some(rev) = repo["rev"].as_str() {
                    self.add(rev, doc.location(&format!("/repos/{i}/rev")), true);
                } else {
                    self.errors.push("missing or invalid installer rev".into());
                }
            }
            let Some(hooks) = repo["hooks"].as_array() else {
                self.errors.push(format!("expected hooks at repos/{i}"));
                continue;
            };
            for (j, hook) in hooks.iter().enumerate() {
                if !hook.is_object() {
                    self.errors
                        .push(format!("expected a hook mapping at repos/{i}/hooks/{j}"));
                    continue;
                }
                let Some(deps) = hook.get("additional_dependencies") else {
                    continue;
                };
                let path = format!("/repos/{i}/hooks/{j}/additional_dependencies");
                let Some(items) = deps.as_array() else {
                    self.errors.push(format!("expected a list at {path}"));
                    continue;
                };
                for (k, item) in items.iter().enumerate() {
                    if let Some(value) = item.as_str() {
                        self.requirement(value, doc.location(&format!("{path}/{k}")));
                    } else {
                        self.errors
                            .push(format!("invalid requirement at {path}/{k}"));
                    }
                }
            }
        }
        Ok(())
    }

    fn toml(&mut self, source: &str, script: bool) -> Result<(), String> {
        let metadata;
        let (text, offset) = if script {
            let (body, start) = script_metadata(source)?;
            metadata = body;
            (metadata.as_str(), start)
        } else {
            (source, 0)
        };
        let document = toml_edit::Document::parse(text).map_err(|e| e.to_string())?;
        let table: &dyn toml_edit::TableLike = if script {
            document.as_table()
        } else {
            if let Some(groups) = document.get("dependency-groups") {
                self.dependency_groups(groups);
            }
            let Some(project) = document.get("project") else {
                return Ok(());
            };
            project.as_table_like().ok_or("expected a project table")?
        };
        if !script
            && let Some(dynamic) = table.get("dynamic")
            && dynamic.as_array().is_none_or(|a| {
                a.iter()
                    .any(|v| v.as_str().is_none_or(|s| s == "dependencies"))
            })
        {
            self.errors
                .push("cannot determine dynamic project dependencies".into());
        }
        if let Some(deps) = table.get("dependencies") {
            for dep in deps.as_array().ok_or("expected a dependencies array")? {
                if let (Some(value), Some(span)) = (dep.as_str(), dep.span()) {
                    self.requirement(value, offset + span.start..offset + span.end);
                } else {
                    self.errors
                        .push("invalid dependency in dependencies array".into());
                }
            }
        }
        Ok(())
    }

    fn dependency_groups(&mut self, groups: &toml_edit::Item) {
        let Some(table) = groups.as_table_like() else {
            self.errors
                .push("expected a dependency-groups table".into());
            return;
        };
        // Every group participates. Validate includes without expanding shared subgraphs.
        let mut includes = BTreeMap::new();
        for (name, item) in table.iter() {
            let targets = includes.entry(normalize(name)).or_insert_with(Vec::new);
            let Some(deps) = item.as_array() else {
                self.errors
                    .push(format!("expected an array in dependency group {name}"));
                continue;
            };
            for (index, dep) in deps.iter().enumerate() {
                if let (Some(value), Some(span)) = (dep.as_str(), dep.span()) {
                    if pyreq::Requirement::parse(value).is_err() {
                        self.errors.push(format!(
                            "invalid Python requirement in dependency group {name}[{index}]"
                        ));
                        continue;
                    }
                    self.requirement(value, span);
                } else if let Some(target) = dep
                    .as_inline_table()
                    .filter(|t| t.len() == 1)
                    .and_then(|t| t.get("include-group"))
                    .and_then(toml_edit::Value::as_str)
                {
                    targets.push(normalize(target));
                } else {
                    self.errors.push(format!(
                        "invalid requirement or include in dependency group {name}"
                    ));
                }
            }
        }
        if includes.len() != table.len() {
            self.errors
                .push("ambiguous normalized dependency group names".into());
        }
        let mut incoming: BTreeMap<_, usize> = includes.keys().map(|k| (k, 0)).collect();
        for target in includes.values().flatten() {
            if let Some(count) = incoming.get_mut(target) {
                *count += 1;
            } else {
                self.errors
                    .push(format!("missing included dependency group {target}"));
            }
        }
        let mut ready: Vec<_> = incoming
            .iter()
            .filter_map(|(&name, &n)| (n == 0).then_some(name))
            .collect();
        while let Some(name) = ready.pop() {
            incoming.remove(name);
            for target in &includes[name] {
                if let Some(n) = incoming.get_mut(target) {
                    *n -= 1;
                    if *n == 0 {
                        ready.push(target);
                    }
                }
            }
        }
        if !incoming.is_empty() {
            self.errors
                .push("cycle in dependency group includes".into());
        }
    }

    fn uv_lock(&mut self, source: &str) -> Result<(), String> {
        let document = toml_edit::Document::parse(source).map_err(|e| e.to_string())?;
        let packages = document
            .get("package")
            .and_then(toml_edit::Item::as_array_of_tables)
            .ok_or("expected [[package]] entries in uv lock")?;
        let mut worker = None;
        for package in packages {
            let Some(name) = package.get("name").and_then(toml_edit::Item::as_str) else {
                self.errors.push("missing package name in uv lock".into());
                continue;
            };
            if normalize(name) == "omnicaliber-worker" && worker.replace(package).is_some() {
                return Err("ambiguous worker resolution in uv lock".into());
            }
        }
        let version = worker
            .ok_or("missing omnicaliber-worker in uv lock")?
            .get("version")
            .ok_or("missing resolved worker version")?;
        let (Some(value), Some(span)) = (version.as_str(), version.span()) else {
            return Err("invalid resolved worker version".into());
        };
        self.add(value, span, false);
        Ok(())
    }
}

fn normalize(name: &str) -> String {
    static SEPARATORS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new("[-_.]+").unwrap_or_else(|error| panic!("invalid name pattern: {error}"))
    });
    SEPARATORS.replace_all(name, "-").to_ascii_lowercase()
}

fn installer_repo(url: &str) -> bool {
    let url = url.trim_end_matches('/');
    url.strip_suffix(".git")
        .unwrap_or(url)
        .eq_ignore_ascii_case(INSTALLER)
}

fn script_metadata(source: &str) -> Result<(String, usize), String> {
    let mut lines = source.split_inclusive('\n');
    let mut offset = 0;
    for line in lines.by_ref() {
        offset += line.len();
        if line.trim_end_matches(['\r', '\n']) == "# /// script" {
            let mut body = String::new();
            for line in lines.by_ref() {
                let content = line.trim_end_matches(['\r', '\n']);
                if content == "# ///" {
                    if lines.any(|l| l.trim_end_matches(['\r', '\n']) == "# /// script") {
                        return Err("multiple script blocks".into());
                    }
                    return Ok((body, offset));
                }
                if content != "#" && !content.starts_with("# ") {
                    break;
                }
                // Keep the original byte positions of dependency strings.
                body.push(' ');
                body.push_str(&line[1..]);
            }
            break;
        }
    }
    Err("expected a complete inline script metadata block".into())
}

impl Options {
    fn pins(&self, path: &str, text: &str, report: &mut CheckResult) -> Vec<Pin> {
        let mut pins = Pins {
            options: self,
            exact: vec![],
            errors: vec![],
        };
        let parsed = match path.rsplit_once('.').map(|(_, ext)| ext) {
            Some("yaml" | "yml") => pins.yaml(text),
            Some("lock") => pins.uv_lock(text),
            Some("py") => pins.toml(text, true),
            Some("toml") => pins.toml(text, false),
            _ => Err("unsupported version pin file".into()),
        };
        if let Err(error) = parsed {
            pins.errors.push(error);
        }
        if pins.errors.is_empty() && pins.exact.is_empty() && self.groups != default_groups() {
            pins.errors
                .push("no supported OmniCaliber pin in required file".into());
        }
        for error in pins.errors {
            report.errors.push(format!("{path}: {error}").into());
        }
        let mut newlines = text.match_indices('\n').peekable();
        let mut line = 1;
        pins.exact.sort_by_key(|p| p.span.start);
        for pin in &mut pins.exact {
            while newlines.next_if(|(i, _)| *i < pin.span.start).is_some() {
                line += 1;
            }
            pin.line = line;
        }
        pins.exact
    }

    fn check(&self, file: &SourceFile<'_>, files: &dyn LinkedFiles) -> CheckResult {
        let mut report = CheckResult::default();
        let Some(group) = self
            .groups
            .iter()
            .find(|g| g.iter().any(|p| p == file.path))
        else {
            files.report_empty_targets("no pin group for this path");
            return report;
        };
        let mut releases: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut primary = None;
        let mut related = Vec::new();
        for path in group {
            let peer = if path == file.path {
                None
            } else {
                match files.read(path) {
                    Linked::Found(target) => Some(target),
                    failure => {
                        report.errors.push(
                            format!("cannot read required pin file {path}: {failure:?}").into(),
                        );
                        continue;
                    }
                }
            };
            let text = peer
                .as_ref()
                .map_or(file.source, |target| target.text.as_ref());
            for pin in self.pins(path, text, &mut report) {
                let locations = releases.entry(pin.version).or_default();
                let location = format!("{path}:{}", pin.line);
                if locations.last() != Some(&location) {
                    locations.push(location);
                }
                if let Some(target) = &peer {
                    related.push(target.cited(pin.span));
                } else if primary.is_none() {
                    primary = Some(pin.span);
                } else {
                    related.push(RelatedLocation::SameArtifact(pin.span));
                }
            }
        }
        if releases.len() > 1 {
            files.group_findings();
            let versions = releases
                .into_iter()
                .map(|(version, paths)| format!("{version} at {}", paths.join(", ")))
                .collect::<Vec<_>>()
                .join("; ");
            let mut refresh = String::new();
            for path in group {
                if let Some(script) = path.strip_suffix(".lock").filter(|s| {
                    std::path::Path::new(s)
                        .extension()
                        .is_some_and(|ext| ext == "py")
                }) {
                    let argument = if !script.starts_with('-')
                        && script
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"./_-".contains(&b))
                    {
                        script.to_owned()
                    } else {
                        format!("'./{}'", script.replace('\'', "'\\''"))
                    };
                    let _ = write!(refresh, " Run uv lock --script {argument}.");
                }
            }
            report.findings.push(Finding {
                rule_id: omnicaliber_core::rule_id::RuleId::from_static(RULE),
                finding_code: Some("mismatch".into()),
                reference_type: None,
                structured: None,
                message: format!("OmniCaliber pins disagree: {versions}. Choose one release, align the installer and worker pins, and refresh affected locks.{refresh}"),
                span: primary.unwrap_or(0..0),
                related,
                frequency: None,
                confidence: None,
                fix: None,
            });
        }
        report
    }
}
