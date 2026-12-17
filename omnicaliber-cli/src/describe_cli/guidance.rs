//! Compact writing instructions from the same selection as detailed Markdown.
use std::collections::BTreeMap;
use std::fmt::Write;
use std::path::Path;

use omnicaliber_core::artifacts::evidence::Snapshot;
use omnicaliber_core::describe::{Description, RuleDescription};

/// Keep untrusted labels inside one Markdown code span, even for unusual filenames.
fn label(value: &str) -> String {
    let mut out = String::from("`");
    for c in value.chars() {
        if c.is_control() || matches!(c, '`' | '<' | '>' | '\\') || c.is_whitespace() && c != ' ' {
            out.extend(c.escape_unicode());
        } else {
            out.push(c);
        }
    }
    out.push('`');
    out
}

// References can resolve to resources embedded in the schema. Never fetch them.
fn safe_reference(reference: &str) -> bool {
    let (resource, fragment) = reference.split_once('#').unwrap_or((reference, ""));
    let safe = |text: &str| {
        text.chars()
            .all(|c| c.is_ascii_alphanumeric() || "/~_$.-".contains(c))
    };
    if !safe(fragment) || reference.is_empty() {
        return false;
    }
    if let Some(uri) = resource
        .strip_prefix("https://")
        .or_else(|| resource.strip_prefix("http://"))
    {
        return safe(uri) && !uri.starts_with('/') && !uri.is_empty();
    }
    resource.is_empty()
        || (safe(resource)
            && Path::new(resource)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("json")))
}

fn schema_location(line: &mut String, rule: &RuleDescription, config: Option<&Path>) {
    if let (Some(file), Some(pointer)) = (
        config.and_then(Path::to_str),
        rule.source
            .as_ref()
            .and_then(|source| source.options_pointer.as_ref()),
    ) {
        let _ = write!(
            line,
            " See {} at {}.",
            label(file),
            label(&format!("{pointer}/schema"))
        );
    } else {
        line.push_str(" Schema source unknown. Inspect resolved options.schema.");
    }
    if let Some(reference) = rule.options["schema"]["$ref"].as_str()
        && safe_reference(reference)
    {
        let _ = write!(line, " Schema reference {}.", label(reference));
    }
}

fn advice(rule: &RuleDescription, config: Option<&Path>) -> String {
    let gate = if rule.blocks { "Required" } else { "Advice" };
    let mut line = format!("- **{gate}** {}", label(&rule.id));
    if let Some(kind) = &rule.requires {
        let _ = write!(line, " only for type {}", label(kind));
    }
    line.push_str(". ");
    if let Some(instruction) = &rule.guidance {
        line.push_str(instruction);
    } else if let Some(trigger) = &rule.summary {
        line.push_str("_Finding to avoid_ ");
        line.push_str(trigger);
    } else {
        line.push_str("No writing guidance available. Consult the rule author and run lint.");
    }
    if matches!(
        rule.id.as_str(),
        "omnicaliber/json-schema" | "omnicaliber/front-matter-schema"
    ) {
        schema_location(&mut line, rule, config);
    } else if rule
        .options
        .as_object()
        .is_some_and(|options| !options.is_empty())
    {
        line.push_str(" Inspect configured options locally.");
    }
    if rule.projections.is_some() || rule.sets.is_some() || rule.derivations.is_some() {
        line.push_str(" Inspect input scope locally.");
    }
    if rule.unavailable.is_some() {
        line.push_str(" Check unavailable.");
    }
    if let Some(threshold) = rule.confidence_threshold {
        let _ = write!(line, " Minimum confidence {threshold}.");
    }
    if !rule.allow_inline_suppression {
        line.push_str(" No inline suppression.");
    }
    line
}

fn common_directory<'a>(paths: &[&'a Path]) -> Option<&'a Path> {
    let mut base = paths.first()?.parent()?;
    while !paths
        .iter()
        .all(|path| path.starts_with(base) && *path != base)
    {
        base = base.parent()?;
    }
    Some(base)
}

fn names(paths: &[&Path], indices: &[usize]) -> String {
    indices
        .iter()
        .map(|&i| label(&paths[i].to_string_lossy()))
        .collect::<Vec<_>>()
        .join(", ")
}

// Count exceptions within the same extension before shortening directory names.
fn extension_scope(paths: &[&Path], selected: &[usize], others: &[usize]) -> String {
    let first = paths[selected[0]];
    let Some(ext) = first.extension().filter(|_| selected.len() > 1) else {
        return names(paths, selected);
    };
    let kind = format!("extension {}", label(&ext.to_string_lossy()));
    if others.is_empty() {
        return kind;
    }
    if others.len() <= 3 && others.len() < selected.len() {
        return format!("{kind} except {}", names(paths, others));
    }
    let mut excluded = BTreeMap::<&Path, Vec<usize>>::new();
    for &i in others {
        for dir in paths[i].ancestors().skip(1) {
            excluded.entry(dir).or_default().push(i);
        }
    }
    let mut directories = BTreeMap::<&Path, Vec<usize>>::new();
    let mut literals = Vec::new();
    for &i in selected {
        let dir = paths[i]
            .ancestors()
            .skip(1)
            .take_while(|parent| {
                !parent.as_os_str().is_empty()
                    && excluded.get(parent).is_none_or(|skip| skip.len() <= 3)
            })
            .last();
        if let Some(dir) = dir {
            directories.entry(dir).or_default().push(i);
        } else {
            literals.push(i);
        }
    }
    let mut parts = Vec::new();
    for (dir, files) in directories {
        let skip = excluded.get(dir).map_or(&[][..], Vec::as_slice);
        if files.len() > 1 && files.len() > skip.len() {
            let mut part = format!("{kind} under {}", label(&dir.to_string_lossy()));
            if !skip.is_empty() {
                let _ = write!(part, " except {}", names(paths, skip));
            }
            parts.push(part);
        } else {
            literals.extend(files);
        }
    }
    if !literals.is_empty() {
        parts.push(names(paths, &literals));
    }
    parts.join(" or ")
}

fn heading(paths: &[&Path], indices: &[usize]) -> String {
    if indices.len() == paths.len() {
        return "All matched files".into();
    }
    if indices.len() <= 2 {
        return format!("Additional rules for {}", names(paths, indices));
    }
    let mut by_extension = BTreeMap::<_, (Vec<usize>, Vec<usize>)>::new();
    let mut exceptions = Vec::new();
    for (i, path) in paths.iter().enumerate() {
        let (selected, others) = by_extension.entry(path.extension()).or_default();
        if indices.binary_search(&i).is_ok() {
            selected.push(i);
        } else {
            others.push(i);
            exceptions.push(i);
        }
    }
    if exceptions.len() <= 3 && exceptions.len() < indices.len() {
        return format!("All matched files except {}", names(paths, &exceptions));
    }
    let scopes = by_extension
        .values()
        .filter(|(selected, _)| !selected.is_empty())
        .map(|(selected, others)| extension_scope(paths, selected, others))
        .collect::<Vec<_>>();
    format!("Additional rules for {}", scopes.join(" or "))
}

pub(super) fn render(
    document: &Description,
    filtered: bool,
    config: Option<&Path>,
) -> Result<String, String> {
    let mut lines = vec!["## Writing rules".to_owned(), String::new()];
    let mut paths: Vec<_> = document
        .files
        .iter()
        .filter_map(|file| file.path.as_deref().map(Path::new))
        .collect();
    if !paths.is_empty() {
        let base = common_directory(&paths)
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        for path in &mut paths {
            *path = path.strip_prefix(base).unwrap_or(path);
        }
        let base = label(&base.to_string_lossy());
        if let [path] = paths.as_slice() {
            lines.push(format!(
                "Apply these rules only to {} under {base}.",
                label(&path.to_string_lossy())
            ));
        } else {
            lines.push(format!("Apply every matching section to the {} matched paths under {base} only. Check new paths separately.", paths.len()));
        }
        lines.push(String::new());
    }
    if filtered {
        lines.push("Only the requested rules are shown.".into());
        lines.push(String::new());
    }
    let mut paths_by_line = BTreeMap::<String, Vec<usize>>::new();
    for (index, file) in document.files.iter().enumerate() {
        if file.rules.is_empty() {
            paths_by_line
                .entry("- No selected rules.".into())
                .or_default()
                .push(index);
        }
        for rule in &file.rules {
            paths_by_line
                .entry(advice(rule, config))
                .or_default()
                .push(index);
        }
    }
    if document.files.is_empty() {
        lines.push("No paths resolved.".into());
    }
    let mut groups = BTreeMap::<Vec<usize>, Vec<String>>::new();
    for (line, paths) in paths_by_line {
        groups.entry(paths).or_default().push(line);
    }
    let mut groups: Vec<_> = groups.into_iter().collect();
    groups.sort_by_key(|(indices, _)| std::cmp::Reverse(indices.len()));
    for (indices, rules) in groups {
        let title = if paths.is_empty() {
            "Repository defaults only. Check the target path for overrides.".into()
        } else {
            heading(&paths, &indices)
        };
        lines.push(format!("### {title}"));
        lines.push(String::new());
        lines.extend(rules);
        lines.push(String::new());
    }
    lines.push(
        "Keep project policy unchanged. Inspect settings with `omnicaliber describe PATH`. Run `omnicaliber PATH` after writing. Reuse the same config and format flags."
            .into(),
    );
    // Include omitted parameters and routing in drift checks without copying them into prompts.
    let bytes = serde_json::to_vec(&document.files).map_err(|error| error.to_string())?;
    lines.push(format!(
        "\n<!-- Policy SHA-256 {} -->",
        Snapshot::new(&bytes).digest()
    ));
    Ok(lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_scopes_are_relative_to_the_matched_set() {
        let paths = [
            "a.md",
            "b.md",
            "c.md",
            "d.md",
            "docs/a.md",
            "docs/b.md",
            "docs/c.md",
            "docs/d.md",
            "docs/x.html",
            "x.html",
            "y.html",
        ]
        .map(Path::new);
        assert_eq!(
            heading(&paths, &[4, 5, 6]),
            "Additional rules for extension `md` under `docs` except `docs/d.md`"
        );
        assert_eq!(
            heading(&paths, &[8, 9, 10]),
            "Additional rules for extension `html`"
        );
        assert_eq!(
            heading(&paths, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9]),
            "All matched files except `y.html`"
        );
    }

    #[test]
    fn schema_references_exclude_credentials_queries_and_markup() {
        for reference in [
            "schema.json",
            "#/$defs/doc",
            "https://example.org/schema.json",
        ] {
            assert!(safe_reference(reference));
        }
        for reference in [
            "https://user:password@example.org",
            "https://example.org/?key=secret",
            "#/
command",
            "javascript:alert(1)",
        ] {
            assert!(!safe_reference(reference));
        }
    }
}
