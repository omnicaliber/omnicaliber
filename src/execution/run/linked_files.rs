//! Bounded reading of the files that `omnicaliber-sync` directives link, for
//! core's linked-source stage (ADR 0052).
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock, PoisonError},
};

use crate::execution::linked_source::{
    BaseFile, BaseRevision, Formats, Linked, LinkedFiles, LinkedInputs, SourceFacts, linked_facts,
};

use super::read_log::ReadLog;
use crate::{formats::Format, plugins::resolved_path, texts::Texts};

/// The checkout that linked paths resolve against. One value serves one run,
/// so each run reads linked files afresh.
pub struct Checkout {
    /// Where to look for the Git work tree.
    start: PathBuf,
    pub(super) incoming: HashMap<String, Vec<usize>>,
    root: OnceLock<Result<PathBuf, String>>,
    /// Read before the disk.
    texts: Texts,
    /// Linked files by path.
    cache: Mutex<HashMap<String, Linked>>,
    /// The format that the user named for every file in the run.
    named: Option<Format>,
    /// The revision co-change compares with, when the caller supplied one.
    base: Option<String>,
    resolved_base: OnceLock<Result<GitBase, String>>,
    /// Receives the path of each linked file, even a missing one.
    log: ReadLog,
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
    #[must_use]
    pub fn new(start: PathBuf) -> Self {
        Self {
            start,
            incoming: HashMap::new(),
            root: OnceLock::new(),
            texts: Texts::default(),
            cache: Mutex::default(),
            named: None,
            base: None,
            resolved_base: OnceLock::new(),
            log: ReadLog::default(),
        }
    }

    /// Log the linked files that the run reads.
    #[must_use]
    pub fn with_log(mut self, log: ReadLog) -> Self {
        self.log = log;
        self
    }

    /// Compare blocks with their targets at the merge-base of `HEAD` and
    /// `reference` (co-change).
    #[must_use]
    pub fn with_base(mut self, reference: Option<String>) -> Self {
        self.base = reference;
        self
    }

    /// Read the run's Markdown and MDX files as the format that `--format` names.
    #[must_use]
    pub fn with_format(mut self, named: Option<&str>) -> Self {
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

    /// Read these texts instead of their files on disk.
    #[must_use]
    pub fn with_texts(mut self, texts: Texts) -> Self {
        self.texts = texts;
        self
    }

    /// Directory used for checkout-relative links.
    ///
    /// # Errors
    /// The root could not be resolved.
    pub fn root(&self) -> Result<&Path, String> {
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

    /// Read linked files again, because the run fixed one.
    pub fn refresh(&self) {
        self.cache
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }

    /// Access to the files that the file at the absolute `path` links. Errors call
    /// it `display`.
    ///
    /// # Errors
    /// Rejects a file outside the checkout, or an unresolvable checkout root.
    pub fn reader(&self, path: &Path, display: &str, format: Format) -> Result<Reader<'_>, String> {
        let root = self.root()?;
        let checked = resolved_path(path)?
            .strip_prefix(root)
            .map_err(|_| format!("{display} is outside the checkout {}", root.display()))?
            .to_str()
            .ok_or_else(|| format!("{display} is not UTF-8"))?
            .replace('\\', "/");
        Ok(Reader {
            checkout: self,
            root,
            checked,
            format,
        })
    }
}

/// Cached linked-file access inside the checkout root, for one checked file.
pub struct Reader<'a> {
    checkout: &'a Checkout,
    root: &'a Path,
    /// The checked file's slash-separated path relative to the root.
    checked: String,
    format: Format,
}

impl Reader<'_> {
    /// What the linked-source stage reads beside the checked file.
    #[must_use]
    pub fn inputs(&self) -> LinkedInputs<'_> {
        LinkedInputs {
            path: &self.checked,
            files: self,
        }
    }

    fn formats(&self) -> Formats<'_> {
        Formats {
            checked: &self.checked,
            format: self.format,
            named: self.checkout.named,
        }
    }
}

impl LinkedFiles for Reader<'_> {
    fn incoming(&self) -> Option<&[usize]> {
        self.checkout.incoming.get(&self.checked).map(Vec::as_slice)
    }

    fn read(&self, path: &str) -> Linked {
        let Ok(mut cache) = self.checkout.cache.lock() else {
            return Linked::Unreadable("linked-file cache is poisoned".into());
        };
        cache
            .entry(path.to_owned())
            .or_insert_with(|| {
                self.checkout.log.note_below(self.root, path);
                match load(self.root, &self.checkout.texts, path) {
                    Ok(text) => linked_facts(path, &text, self.formats().facts(path, &text)),
                    Err(linked) => linked,
                }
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
        self.formats().base_facts(path, earlier, text)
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

fn load(root: &Path, texts: &Texts, path: &str) -> Result<String, Linked> {
    let absolute = root.join(path);
    let Some(text) = texts.get(&absolute) else {
        return read_inside(root, &absolute);
    };
    if !resolved_path(&absolute).is_ok_and(|resolved| resolved.starts_with(root)) {
        return Err(Linked::OutsideRoot);
    }
    String::from_utf8(text.to_vec()).map_err(|_| Linked::Unreadable("not UTF-8 text".into()))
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
