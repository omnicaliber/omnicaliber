//! Find attached value directives one edge back from a focused selection.
use super::{Arguments, RunInput, discovery};
use omnicaliber_core::{
    config::{Config, Exclusions, ScopedConfig},
    execution::{
        linked_source::{Formats, can_declare_synced_value},
        run::{Incoming, linked_files::Checkout},
    },
};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

const RULE: &str = "omnicaliber/sync";

pub(super) fn enabled(config: &Config, args: &Arguments, inputs: &[RunInput]) -> bool {
    (args.pre_commit || inputs.iter().any(|input| input.path().is_some()))
        && (args.selected.is_empty() || args.selected.iter().any(|id| id == RULE))
        && (config.rules.get(RULE).is_some_and(|rule| rule.enabled)
            || config.overrides.iter().any(|scope| {
                scope
                    .rules
                    .get(RULE)
                    .is_some_and(|rule| rule.enabled == Some(true))
            }))
}

fn aliases(path: &Path, root: &Path, targets: &HashSet<PathBuf>) -> Result<bool, String> {
    if targets.contains(path) {
        return Ok(true);
    }
    let mut current = root.to_owned();
    let mut pending = path
        .strip_prefix(root)
        .map_err(|e| e.to_string())?
        .to_path_buf();
    for _ in 0..40 {
        let mut redirected = false;
        let mut parts = pending.components();
        while let Some(part) = parts.next() {
            if part == std::path::Component::ParentDir {
                if current == root {
                    return Ok(false);
                }
                current.pop();
                continue;
            }
            current.push(part);
            match current.symlink_metadata() {
                Ok(meta) if meta.is_symlink() => {
                    if targets.contains(&current) {
                        return Ok(true);
                    }
                    let link = current.read_link().map_err(|e| e.to_string())?;
                    current.pop();
                    let next = current.join(link).join(parts.as_path());
                    let Ok(rest) = next.strip_prefix(root) else {
                        return Ok(false);
                    };
                    pending = rest.to_path_buf();
                    root.clone_into(&mut current);
                    redirected = true;
                    break;
                }
                Ok(_) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
                Err(error) => return Err(error.to_string()),
            }
        }
        if !redirected {
            return Ok(targets.contains(&current)
                || current.canonicalize().is_ok_and(|p| targets.contains(&p)));
        }
    }
    Err("too many symlinks".into())
}

fn candidates(
    config: &ScopedConfig,
    args: &Arguments,
    root: &Path,
    cwd: &Path,
    exclusions: &Exclusions,
) -> discovery::Walk {
    let accepts = |path: &Path| {
        config
            .format(None, Some(path))
            .is_ok_and(|format| can_declare_synced_value(&path.to_string_lossy(), format))
    };
    discovery::walk(
        root,
        None,
        &discovery::Filters {
            literal_only: false,
            respect_ignore: !args.no_ignore,
            accepts: &accepts,
            exclusions,
            force_exclude: true,
            baselines: &[],
            reaches_set: &|_| Ok(false),
        },
        cwd,
    )
}

fn protect_source(
    args: &Arguments,
    cwd: &Path,
    root: &Path,
    path: &Path,
    display: &Path,
) -> Result<(), String> {
    if args.uses_baseline() && display.is_absolute() {
        return Err(format!(
            "{} is outside the current directory. Run from the checkout root {}",
            path.display(),
            root.display()
        ));
    }
    if let Some(output) = &args.write_baseline
        && (super::baseline::output_key(cwd, output)? == super::baseline::file_key(cwd, path)?
            || same_file::is_same_file(output, path).unwrap_or(false))
    {
        return Err(format!(
            "baseline output must not overwrite {}",
            display.display()
        ));
    }
    Ok(())
}

pub(super) fn discover(
    config: &ScopedConfig,
    args: &Arguments,
    inputs: &[RunInput],
    exclusions: &Exclusions,
) -> Result<Incoming, String> {
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    let checkout = Checkout::new(cwd.clone());
    let root = checkout.root()?;
    let direct: HashSet<_> = inputs
        .iter()
        .filter_map(RunInput::path)
        .map(|p| p.canonicalize().unwrap_or_else(|_| p.to_owned()))
        .collect();
    let mut targets = direct.clone();
    if args.pre_commit {
        for path in &args.files {
            let path = cwd.join(path);
            if !args.force_exclude || !exclusions.excludes_file(&path) {
                if let Ok(real) = path.canonicalize()
                    && real.starts_with(root)
                {
                    targets.insert(real);
                }
                targets.insert(path);
            }
        }
    }
    if targets.is_empty() {
        return Ok(Incoming::new(
            omnicaliber_core::rule_id::RuleId::from_static(RULE),
        ));
    }
    let walk = candidates(config, args, root, &cwd, exclusions);
    let mut search = Incoming::new(omnicaliber_core::rule_id::RuleId::from_static(RULE));
    for error in walk.errors {
        search.errors.push((root.display().to_string(), error));
    }
    let cache = &args.host.cache.network;
    let mut index = Index::load(cache.directory(), root, cache.no_cache);

    let mut enabled = config.builtin_enabled(RULE);
    for path in walk.found {
        if direct.contains(&path) {
            continue;
        }
        let relative = path
            .strip_prefix(root)
            .map_err(|e| e.to_string())?
            .to_string_lossy()
            .replace('\\', "/");
        let mut inspect = || -> Result<_, String> {
            if !enabled(&path)? {
                return Ok(None);
            }
            let source =
                std::fs::read_to_string(&path).map_err(|e| format!("read sync candidate: {e}"))?;
            if !source.contains("omnicaliber-sync:") {
                return Ok(None);
            }
            let format = config.format(None, Some(&path))?;
            let formats = Formats {
                checked: &relative,
                format,
                named: None,
            };
            let mut starts = Vec::new();
            for (start, target) in index.links(&formats, &source)? {
                match aliases(&root.join(target), root, &targets) {
                    Ok(true) => starts.push(*start),
                    Ok(false) => {}
                    Err(e) => search
                        .errors
                        .push((relative.clone(), format!("resolve {target}: {e}"))),
                }
            }
            Ok((!starts.is_empty()).then_some((starts, source.into_bytes())))
        };
        match inspect() {
            Ok(Some((starts, bytes))) => {
                let display = path.strip_prefix(&cwd).unwrap_or(&path);
                protect_source(args, &cwd, root, &path, display)?;
                search.offsets.insert(relative, starts);
                search.sources.push((RunInput::file(&cwd, display), bytes));
            }
            Ok(None) => {}
            Err(error) => search.errors.push((relative, error)),
        }
    }
    if search.errors.is_empty() {
        index.publish();
    }
    Ok(search)
}

// Without a continuous change feed, enumerate candidates on every invocation.
// Reuse only declaration parsing, after validating current bytes and provider.
type Entries = std::collections::BTreeMap<String, (String, Vec<(usize, String)>)>;

struct Index {
    path: Option<PathBuf>,
    previous: Entries,
    current: Entries,
}

fn digest(bytes: &[u8]) -> String {
    omnicaliber_core::artifacts::evidence::Snapshot::new(bytes)
        .digest()
        .to_owned()
}

impl Index {
    fn load(directory: &Path, root: &Path, disabled: bool) -> Self {
        let path = (!disabled).then(|| {
            directory.join(format!(
                "links-{}.index",
                digest(root.as_os_str().as_encoded_bytes())
            ))
        });
        let previous = path
            .as_ref()
            .and_then(|path| {
                let bytes = std::fs::read(path).ok()?;
                let (checksum, data) = bytes.split_at_checked(64)?;
                if digest(data).as_bytes() != checksum {
                    return None;
                }
                serde_json::from_slice(data).ok()
            })
            .unwrap_or_default();
        Self {
            path,
            previous,
            current: Entries::new(),
        }
    }

    fn links(&mut self, formats: &Formats<'_>, source: &str) -> Result<&[(usize, String)], String> {
        let name = formats.checked;
        let key = format!(
            "2:{}:{:?}:{}",
            env!("CARGO_PKG_VERSION"),
            formats.format,
            digest(source.as_bytes())
        );
        let entry = match self.previous.get(name) {
            Some(entry) if entry.0 == key => entry.clone(),
            _ => {
                let targets = formats.facts(name, source)?.map_or_else(Vec::new, |facts| {
                    rules_engineering::evaluation::sync::value_targets(name, &facts)
                });
                (key, targets)
            }
        };
        Ok(&self.current.entry(name.into()).or_insert(entry).1)
    }

    fn publish(&self) {
        use std::io::Write as _;
        if self.previous == self.current {
            return;
        }
        let Some(path) = &self.path else { return };
        let Some(dir) = path.parent() else { return };
        let Ok(data) = serde_json::to_vec(&self.current) else {
            return;
        };
        if std::fs::create_dir_all(dir).is_err() {
            return;
        }
        omnicaliber_core::cache_directory::ignore_generated_files(dir);
        if let Ok(mut file) = tempfile::NamedTempFile::new_in(dir)
            && file.write_all(digest(&data).as_bytes()).is_ok()
            && file.write_all(&data).is_ok()
        {
            let _ = file.persist(path);
        }
    }
}
