//! Migration limit for alternate report construction outside execution.
#![allow(clippy::unwrap_used, reason = "repository source inspection")]
use std::path::Path;

fn constructors(root: &Path, pattern: &regex::Regex) -> usize {
    std::fs::read_dir(root)
        .unwrap()
        .map(|entry| {
            let path = entry.unwrap().path();
            if path.is_dir() {
                if path.ends_with("src/execution") {
                    0
                } else {
                    constructors(&path, pattern)
                }
            } else if path.extension().is_some_and(|extension| extension == "rs")
                && !path.ends_with("src/execution.rs")
            {
                pattern
                    .find_iter(&std::fs::read_to_string(path).unwrap())
                    .count()
            } else {
                0
            }
        })
        .sum()
}

#[test]
fn alternate_report_construction_only_decreases() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let pattern = regex::Regex::new(
        r"\b(?:LintReport|ImageReport|ExtractedImagesReport|GroundedReport|LintOutcome|ImageOutcome|GroundedOutcome)\s*(?:\{|::\s*(?:default|new|from_report|Planned|Evaluated)\s*\()",
    ).unwrap();
    let count: usize = [
        "src",
        "omnicaliber-cli/src",
        "bindings/browser/src",
        "bindings/python/src",
        "bindings/javascript/src",
        "examples",
        "tests",
        "omnicaliber-cli/tests",
    ]
    .iter()
    .map(|path| constructors(&root.join(path), &pattern))
    .sum();
    assert_eq!(
        count, 0,
        "Alternate report constructors increased, or migration advanced: lower this limit when constructors are removed."
    );
}
