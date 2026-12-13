//! Bounded reading of the files that `omnicaliber-sync` directives link, and
//! the source stage that uses them (ADR 0052).
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
};

use omnicaliber_core::{
    execution::{
        linked_source::{
            BaseFile, BaseRevision, Formats, Limited, Linked, LinkedFiles, SourceFacts, SourceFile,
            has_source_comments, linked_facts, lint_linked_source_async,
        },
        run_results::RunReport,
    },
    rules::{Rule, catalog::Analysis},
};

use crate::inputs::Format;

/// Split rules into those the source stage runs and those a format runner runs.
pub(crate) fn split(rules: &[Rule]) -> (Vec<Rule>, Vec<Rule>) {
    rules
        .iter()
        .cloned()
        .partition(|rule| rule.metadata().analysis() == Analysis::LinkedSource)
}

/// Whether the source stage's rules, which start from comments, can check
/// `path`. They need a path to resolve links and to pick a comment syntax, so
/// they never check stdin.
pub(crate) fn reads(path: &Path, format: Format) -> bool {
    format.is_text()
        && path.as_os_str() != "-"
        && has_source_comments(&path.to_string_lossy(), format)
}

/// The checkout that linked paths resolve against. One value serves one run,
/// so each run reads linked files afresh.
pub(crate) struct Checkout {
    /// Where to look for the Git work tree.
    start: PathBuf,
    root: OnceLock<Result<PathBuf, String>>,
    /// Open editor buffers by canonical path, read before the disk.
    buffers: HashMap<PathBuf, String>,
    /// Linked files by path. A file that links itself is kept apart, because
    /// `--format` can change how the checked file is read.
    cache: Mutex<HashMap<(String, bool), Linked>>,
    /// The format that the user named for every file in the run.
    named: Option<Format>,
    /// The revision co-change compares with, when the caller supplied one.
    base: Option<String>,
    resolved_base: OnceLock<Result<GitBase, String>>,
}

/// A resolved base commit and the renames between it and the work tree.
struct GitBase {
    commit: String,
    /// Earlier paths of files renamed since the base, by current path.
    renamed: HashMap<String, String>,
    /// Files deleted since the base without a detected rename.
    deleted: Vec<String>,
}

impl Checkout {
    /// A checkout found from `start`: the Git work tree containing it, or
    /// `start` itself outside Git.
    pub(crate) fn new(start: PathBuf) -> Self {
        Self {
            start,
            root: OnceLock::new(),
            buffers: HashMap::new(),
            cache: Mutex::default(),
            named: None,
            base: None,
            resolved_base: OnceLock::new(),
        }
    }

    /// Compare blocks with their targets at the merge-base of `HEAD` and
    /// `reference` (co-change).
    pub(crate) fn with_base(mut self, reference: Option<String>) -> Self {
        self.base = reference;
        self
    }

    /// Read the run's Markdown and MDX files as the format that `--format` names.
    pub(crate) fn with_format(mut self, named: Option<&str>) -> Self {
        self.named = named.and_then(Format::from_name);
        self
    }

    fn git_base(&self, reference: &str) -> Result<&GitBase, String> {
        self.resolved_base
            .get_or_init(|| {
                let root = self.root()?;
                let bases = git(
                    root,
                    &["merge-base", "--all", "--end-of-options", "HEAD", reference],
                )
                .map_err(|error| format!("no merge-base of HEAD and `{reference}`: {error}"))?;
                // Criss-cross history has several best bases; picking one
                // would compare an arbitrary revision.
                let commit = match bases.split_whitespace().collect::<Vec<_>>().as_slice() {
                    [commit] => (*commit).to_owned(),
                    [] => return Err(format!("no merge-base of HEAD and `{reference}`")),
                    several => {
                        return Err(format!(
                            "HEAD and `{reference}` have {} merge-bases",
                            several.len()
                        ));
                    }
                };
                // Compare the base tree with the work tree, so uncommitted
                // renames count too. NUL separators keep paths verbatim.
                let status = git(
                    root,
                    &[
                        "diff",
                        "--name-status",
                        "-z",
                        "-M",
                        "--end-of-options",
                        &commit,
                        "--",
                    ],
                )?;
                let mut renamed = HashMap::new();
                let mut deleted = Vec::new();
                let mut fields = status.split('\0');
                while let Some(kind) = fields.next() {
                    if kind.starts_with('R') {
                        if let (Some(from), Some(to)) = (fields.next(), fields.next()) {
                            renamed.insert(to.to_owned(), from.to_owned());
                        }
                    } else if kind.starts_with('C') {
                        fields.next();
                        fields.next();
                    } else if kind == "D" {
                        deleted.extend(fields.next().map(str::to_owned));
                    } else if !kind.is_empty() {
                        fields.next();
                    }
                }
                Ok(GitBase {
                    commit,
                    renamed,
                    deleted,
                })
            })
            .as_ref()
            .map_err(Clone::clone)
    }

    /// Read these editor buffers instead of their files on disk.
    pub(crate) fn with_buffers(
        mut self,
        buffers: impl IntoIterator<Item = (PathBuf, String)>,
    ) -> Self {
        self.buffers = buffers
            .into_iter()
            .map(|(path, text)| (canonical(&path), text))
            .collect();
        self
    }

    fn root(&self) -> Result<&Path, String> {
        self.root
            .get_or_init(|| {
                let output = std::process::Command::new("git")
                    .args(["rev-parse", "--show-toplevel"])
                    .current_dir(&self.start)
                    .output();
                let root = match output {
                    Ok(output) if output.status.success() => PathBuf::from(
                        String::from_utf8_lossy(&output.stdout)
                            .trim_end()
                            .to_owned(),
                    ),
                    _ => self.start.clone(),
                };
                root.canonicalize()
                    .map_err(|error| format!("{}: {error}", root.display()))
            })
            .as_deref()
            .map_err(Clone::clone)
    }

    /// Run `rules` over one checked file. `None` when no rule is selected or
    /// no first-party declarations provider reads the file.
    ///
    /// # Errors
    /// Rejects malformed MDX, a file outside the checkout, or an unresolvable
    /// checkout root.
    pub(crate) async fn lint(
        &self,
        path: &Path,
        format: Format,
        source: &str,
        rules: &[Rule],
        services: omnicaliber_core::execution::Services<'_>,
        cancel: &omnicaliber_core::cancellation::Cancellation,
    ) -> Result<Option<RunReport>, String> {
        if rules.is_empty() || path.as_os_str() == "-" {
            return Ok(None);
        }
        // Files no provider reads are outside the rules' scope, wherever they are.
        let shown = path.to_string_lossy();
        let formats = Formats {
            checked: &shown,
            format,
            named: self.named,
        };
        let Some(facts) = formats.facts(&shown, source)? else {
            return Ok(None);
        };
        let root = self.root()?;
        let absolute = canonical(
            &std::env::current_dir()
                .map_err(|e| e.to_string())?
                .join(path),
        );
        let relative = absolute
            .strip_prefix(root)
            .map_err(|_| {
                format!(
                    "{} is outside the checkout {}",
                    path.display(),
                    root.display()
                )
            })?
            .to_str()
            .ok_or_else(|| format!("{} is not UTF-8", path.display()))?
            .replace('\\', "/");
        let reader = Reader {
            checkout: self,
            root,
            formats: Formats {
                checked: &relative,
                ..formats
            },
        };
        Ok(Some(
            lint_linked_source_async(
                &SourceFile {
                    path: &relative,
                    source,
                    facts: &facts,
                },
                rules,
                &Limited::new(&reader),
                services,
                cancel,
            )
            .await,
        ))
    }
}

/// Cached linked-file access inside the checkout root.
struct Reader<'a> {
    checkout: &'a Checkout,
    root: &'a Path,
    formats: Formats<'a>,
}

impl LinkedFiles for Reader<'_> {
    fn read(&self, path: &str) -> Linked {
        let Ok(mut cache) = self.checkout.cache.lock() else {
            return Linked::Unreadable("linked-file cache is poisoned".into());
        };
        cache
            .entry((path.to_owned(), path == self.formats.checked))
            .or_insert_with(|| match load(self.root, &self.checkout.buffers, path) {
                Ok(text) => linked_facts(path, &text, self.formats.facts(path, &text)),
                Err(linked) => linked,
            })
            .clone()
    }

    fn base_revision(&self) -> BaseRevision {
        let Some(reference) = &self.checkout.base else {
            return BaseRevision::NotSupplied;
        };
        match self.checkout.git_base(reference) {
            Ok(base) => BaseRevision::Resolved {
                reference: reference.clone(),
                commit: base.commit.clone(),
            },
            Err(reason) => BaseRevision::Unresolved {
                reference: reference.clone(),
                reason,
            },
        }
    }

    fn deleted(&self) -> Result<Vec<String>, String> {
        let Some(reference) = &self.checkout.base else {
            return Ok(Vec::new());
        };
        Ok(self.checkout.git_base(reference)?.deleted.clone())
    }

    fn base_facts(
        &self,
        path: &str,
        earlier: &str,
        text: &str,
    ) -> Result<Option<SourceFacts>, String> {
        self.formats.base_facts(path, earlier, text)
    }

    fn base(&self, path: &str) -> BaseFile {
        let Some(reference) = &self.checkout.base else {
            return BaseFile::Unreadable("no base revision".into());
        };
        let base = match self.checkout.git_base(reference) {
            Ok(base) => base,
            Err(reason) => return BaseFile::Unreadable(reason),
        };
        let earlier = base.renamed.get(path).map_or(path, String::as_str);
        let object = format!("{}:{earlier}", base.commit);
        // `ls-tree` answers absence with empty output and reports a Git
        // failure, such as a lazy fetch in a partial clone, as an error.
        match git(
            self.root,
            &[
                "ls-tree",
                "-z",
                "--end-of-options",
                &base.commit,
                "--",
                earlier,
            ],
        ) {
            Ok(listing) if listing.is_empty() => return BaseFile::Absent,
            Ok(_) => {}
            Err(error) => return BaseFile::Unreadable(error),
        }
        match git_bytes(self.root, &["cat-file", "blob", &object]) {
            Ok(bytes) if bytes.len() as u64 > MAX_LINKED_BYTES => {
                BaseFile::Unreadable(format!("larger than {MAX_LINKED_BYTES} bytes"))
            }
            Ok(bytes) => match String::from_utf8(bytes) {
                Ok(text) => BaseFile::Found {
                    path: earlier.to_owned(),
                    text: text.into(),
                },
                Err(_) => BaseFile::Unreadable("not UTF-8 text".into()),
            },
            Err(error) => BaseFile::Unreadable(error),
        }
    }
}

fn load(root: &Path, buffers: &HashMap<PathBuf, String>, path: &str) -> Result<String, Linked> {
    let absolute = root.join(path);
    buffers
        .get(&absolute)
        .map_or_else(|| read_inside(root, &absolute), |text| Ok(text.clone()))
}

/// Run Git in `root` and return its standard output as text.
fn git(root: &Path, args: &[&str]) -> Result<String, String> {
    String::from_utf8(git_bytes(root, args)?).map_err(|_| "Git returned non-UTF-8 output".into())
}

fn git_bytes(root: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    let output = std::process::Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .map_err(|error| format!("cannot run Git: {error}"))?;
    if output.status.success() {
        Ok(output.stdout)
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_owned())
    }
}

/// The most bytes read from one linked file.
const MAX_LINKED_BYTES: u64 = 4 * 1024 * 1024;

/// The text of the regular file at `absolute` when it resolves inside `root`.
/// Every later step uses the resolved path, so a symlink can't redirect the
/// read after the containment check.
fn read_inside(root: &Path, absolute: &Path) -> Result<String, Linked> {
    let resolved = match absolute.canonicalize() {
        Ok(resolved) if resolved.starts_with(root) => resolved,
        Ok(_) => return Err(Linked::OutsideRoot),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            // A dangling symlink inside the root may point outside it; report
            // it as missing without following it.
            return Err(Linked::Missing);
        }
        Err(error) => return Err(Linked::Unreadable(error.to_string())),
    };
    match std::fs::metadata(&resolved) {
        Err(error) => return Err(Linked::Unreadable(error.to_string())),
        Ok(metadata) if !metadata.is_file() => {
            return Err(Linked::Unreadable("not a regular file".into()));
        }
        Ok(metadata) if metadata.len() > MAX_LINKED_BYTES => {
            return Err(Linked::Unreadable(format!(
                "larger than {MAX_LINKED_BYTES} bytes"
            )));
        }
        Ok(_) => {}
    }
    match std::fs::read(&resolved).map(String::from_utf8) {
        Ok(Ok(text)) => Ok(text),
        Ok(Err(_)) => Err(Linked::Unreadable("not UTF-8 text".into())),
        Err(error) => Err(Linked::Unreadable(error.to_string())),
    }
}

/// Resolve symlinks in `path`, or in its parent when the file doesn't exist,
/// such as an unsaved editor buffer.
fn canonical(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| {
        match (
            path.parent().and_then(|parent| parent.canonicalize().ok()),
            path.file_name(),
        ) {
            (Some(parent), Some(name)) => parent.join(name),
            _ => path.to_path_buf(),
        }
    })
}
