//! Filesystem persistence for CLI baselines. Matching lives in finding management.
use omnicaliber_core::finding_management::baseline::Baseline;
use std::path::{Component, Path, PathBuf};

pub(crate) fn read(path: &Path) -> Result<Baseline, String> {
    let source =
        std::fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))?;
    Baseline::from_json(&source).map_err(|error| format!("{}: {error}", path.display()))
}

pub(crate) fn write(baseline: &Baseline, path: &Path) -> Result<(), String> {
    use std::io::Write;
    let bytes = baseline.to_json()?;
    let mut temporary = path.as_os_str().to_os_string();
    temporary.push(format!(".{}.tmp", std::process::id()));
    let temporary = PathBuf::from(temporary);
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)
        .map_err(|error| format!("{}: {error}", temporary.display()))?;
    let result = file
        .write_all(&bytes)
        .and_then(|()| file.write_all(b"\n"))
        .and_then(|()| file.sync_all())
        .and_then(|()| std::fs::rename(&temporary, path));
    if result.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    result.map_err(|error| format!("{}: {error}", path.display()))
}
/// Name `path` relative to `cwd`, the invocation directory, so baselines work across checkouts.
pub(crate) fn file_key(cwd: &Path, path: &Path) -> Result<String, String> {
    normalized_key(cwd, path, || {
        "baseline inputs must be inside the current directory".into()
    })
}

pub(crate) fn output_key(cwd: &Path, path: &Path) -> Result<String, String> {
    normalized_key(cwd, path, || {
        format!(
            "--write-baseline {} is outside the current directory. Choose a path inside it, such as ./candidate.json",
            omnicaliber_core::reporting::escape_line(&path.display().to_string())
        )
    })
}

fn normalized_key(
    cwd: &Path,
    path: &Path,
    outside: impl FnOnce() -> String,
) -> Result<String, String> {
    let mut normalized = PathBuf::new();
    for component in cwd.join(path).components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                normalized.pop();
            }
            other => normalized.push(other.as_os_str()),
        }
    }
    let relative = normalized.strip_prefix(cwd).map_err(|_| outside())?;
    relative
        .to_str()
        .map(|path| path.replace(std::path::MAIN_SEPARATOR, "/"))
        .ok_or_else(|| "baseline paths must be UTF-8".into())
}
