//! Host-side source inventory and deterministic registration generation.
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

const SUITES: &[(&str, &str)] = &[
    ("core", "src/rules/definitions/mod.rs"),
    ("standard", "rules-standard/src/lib.rs"),
    ("engineering", "rules-engineering/src/lib.rs"),
    ("contrib", "rules-contrib/src/lib.rs"),
    ("unslop", "rules-unslop/src/lib.rs"),
];

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Declaration {
    source: PathBuf,
    module: Vec<String>,
    name: String,
}

fn rust_files(root: &Path, files: &mut Vec<PathBuf>) -> Result<(), String> {
    let entries =
        std::fs::read_dir(root).map_err(|error| format!("{}: {error}", root.display()))?;
    for entry in entries {
        let path = entry.map_err(|error| error.to_string())?.path();
        if path.is_dir() {
            rust_files(&path, files)?;
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            files.push(path);
        }
    }
    files.sort();
    Ok(())
}

fn parse(path: &Path) -> Result<syn::File, String> {
    let source =
        std::fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))?;
    syn::parse_file(&source).map_err(|error| format!("{}: {error}", path.display()))
}

fn markers(items: &[syn::Item], found: &mut Vec<String>) -> Result<(), String> {
    for item in items {
        match item {
            syn::Item::Macro(item)
                if item
                    .mac
                    .path
                    .segments
                    .last()
                    .is_some_and(|segment| segment.ident == "rule_definition") =>
            {
                let name = syn::parse2::<syn::Ident>(item.mac.tokens.clone()).map_err(|error| {
                    format!("rule_definition! requires one type identifier: {error}")
                })?;
                found.push(name.to_string());
            }
            syn::Item::Mod(item) => {
                if let Some((_, items)) = &item.content {
                    markers(items, found)?;
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn module_file(parent: &Path, module_dir: &Path, item: &syn::ItemMod) -> Result<PathBuf, String> {
    for attr in &item.attrs {
        if attr.path().is_ident("path") {
            if let syn::Meta::NameValue(value) = &attr.meta
                && let syn::Expr::Lit(value) = &value.value
                && let syn::Lit::Str(value) = &value.lit
            {
                return Ok(parent.join(value.value()));
            }
            return Err("module path attribute must be a literal string".into());
        }
    }
    let file = module_dir.join(format!("{}.rs", item.ident));
    let directory = module_dir.join(item.ident.to_string()).join("mod.rs");
    match (file.exists(), directory.exists()) {
        (true, false) => Ok(file),
        (false, true) => Ok(directory),
        (true, true) => Err(format!("ambiguous module {}", item.ident)),
        (false, false) => Err(format!(
            "missing module {} under {}",
            item.ident,
            module_dir.display()
        )),
    }
}

fn walk_items(
    path: &Path,
    module_dir: &Path,
    module: &[String],
    items: &[syn::Item],
    seen: &mut BTreeSet<PathBuf>,
    declarations: &mut Vec<Declaration>,
) -> Result<(), String> {
    for item in items {
        match item {
            syn::Item::Macro(item)
                if item
                    .mac
                    .path
                    .segments
                    .last()
                    .is_some_and(|segment| segment.ident == "rule_definition") =>
            {
                let name = syn::parse2::<syn::Ident>(item.mac.tokens.clone()).map_err(|error| {
                    format!("{}: malformed declaration: {error}", path.display())
                })?;
                declarations.push(Declaration {
                    source: path.to_path_buf(),
                    module: module.to_vec(),
                    name: name.to_string(),
                });
            }
            syn::Item::Mod(item) if item.ident != "generated_registry" => {
                let mut nested = module.to_vec();
                nested.push(item.ident.to_string());
                if let Some((_, items)) = &item.content {
                    walk_items(
                        path,
                        &module_dir.join(item.ident.to_string()),
                        &nested,
                        items,
                        seen,
                        declarations,
                    )?;
                } else {
                    let parent = path.parent().ok_or("source has no parent")?;
                    let next = module_file(parent, module_dir, item)?;
                    walk_module(&next, &nested, seen, declarations)?;
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn walk_module(
    path: &Path,
    module: &[String],
    seen: &mut BTreeSet<PathBuf>,
    declarations: &mut Vec<Declaration>,
) -> Result<(), String> {
    if !seen.insert(path.to_path_buf()) {
        return Err(format!(
            "module source is included twice: {}",
            path.display()
        ));
    }
    let parsed = parse(path)?;
    let parent = path.parent().ok_or("source has no parent")?;
    let module_dir = if path
        .file_name()
        .is_some_and(|name| name == "lib.rs" || name == "mod.rs")
    {
        parent.to_path_buf()
    } else {
        parent.join(path.file_stem().ok_or("module has no stem")?)
    };
    walk_items(path, &module_dir, module, &parsed.items, seen, declarations)
}

fn discover(root: &Path) -> Result<Vec<Declaration>, String> {
    let mut declarations = Vec::new();
    walk_module(root, &[], &mut BTreeSet::new(), &mut declarations)?;
    declarations.sort();
    let mut files = Vec::new();
    rust_files(root.parent().ok_or("suite root has no parent")?, &mut files)?;
    let mut independent = BTreeSet::new();
    for path in files {
        let mut found = Vec::new();
        markers(&parse(&path)?.items, &mut found)?;
        for name in found {
            if !independent.insert((path.clone(), name.clone())) {
                return Err(format!(
                    "duplicate rule declaration {name} in {}",
                    path.display()
                ));
            }
        }
    }
    let reachable: BTreeSet<_> = declarations
        .iter()
        .map(|declaration| (declaration.source.clone(), declaration.name.clone()))
        .collect();
    let discovered = independent;
    if reachable != discovered {
        return Err(format!(
            "orphan rule declarations: {:?}",
            discovered.difference(&reachable).collect::<Vec<_>>()
        ));
    }
    Ok(declarations)
}

fn registration(suite: &str, declarations: &[Declaration]) -> String {
    let mut output = format!(
        r#"// Generated by rule-codegen; edit rule_definition! declarations instead.
use omnicaliber_core::rule_definition::{{Descriptor, RuleDefinition}};

fn registered<D: RuleDefinition>() -> Descriptor {{
    Descriptor::of::<D>().in_suite("{suite}")
}}

pub(super) fn suite() -> Vec<Descriptor> {{
    vec!["#
    );
    if declarations.len() != 1 {
        output.push('\n');
    }
    for declaration in declarations {
        let mut path = vec!["super".to_owned()];
        path.extend(declaration.module.clone());
        path.push(declaration.name.clone());
        if declarations.len() != 1 {
            output.push_str("        ");
        }
        output.push_str("registered::<");
        output.push_str(&path.join("::"));
        output.push_str(">()");
        if declarations.len() != 1 {
            output.push_str(",\n");
        }
    }
    if declarations.len() != 1 {
        output.push_str("    ");
    }
    output.push_str("]\n}\n");
    output
}

fn update(path: &Path, expected: &str, check: bool) -> Result<(), String> {
    if check {
        let actual = std::fs::read_to_string(path).map_err(|error| {
            format!(
                "{}: {error}; run bash tools/rule-codegen/generate.sh",
                path.display()
            )
        })?;
        if actual != expected {
            return Err(format!(
                "generated rule artifact is stale: {}; run bash tools/rule-codegen/generate.sh",
                path.display()
            ));
        }
    } else {
        std::fs::write(path, expected).map_err(|error| format!("{}: {error}", path.display()))?;
    }
    Ok(())
}

fn run() -> Result<(), String> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let check = match args.as_slice() {
        [] => false,
        [argument] if argument == "--check" => true,
        _ => return Err("usage: cargo run -p rule-codegen -- [--check]".into()),
    };
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for (name, path) in SUITES {
        let root_module = root.join(path);
        let declarations = discover(&root_module)?;
        if declarations.is_empty() {
            return Err(format!("suite {name} has no rule declarations"));
        }
        let output = root_module
            .parent()
            .ok_or("root module has no parent")?
            .join("generated_registry.rs");
        let mut generated = registration(name, &declarations);
        if *name == "core" {
            generated = generated.replace("use omnicaliber_core::", "use crate::");
        }
        update(&output, &generated, check)?;
        let inventory: Vec<_> = declarations.iter().map(|declaration| serde_json::json!({
            "source": declaration.source.strip_prefix(&root).unwrap_or(&declaration.source).to_string_lossy(),
            "module": declaration.module.join("::"),
            "definition": declaration.name,
        })).collect();
        let mut inventory =
            serde_json::to_string_pretty(&inventory).map_err(|error| error.to_string())?;
        inventory.push('\n');
        update(
            &root_module
                .parent()
                .ok_or("root module has no parent")?
                .join("rule-inventory.json"),
            &inventory,
            check,
        )?;
    }
    Ok(())
}

fn main() {
    if let Err(error) = run() {
        eprintln!("{error}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT: AtomicUsize = AtomicUsize::new(0);
    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Result<Self, String> {
            let root = std::env::temp_dir().join(format!(
                "omnicaliber-rule-codegen-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir_all(&root).map_err(|error| error.to_string())?;
            Ok(Self(root))
        }
        fn write(&self, name: &str, source: &str) -> Result<(), String> {
            std::fs::write(self.0.join(name), source).map_err(|error| error.to_string())
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn an_orphan_source_declaration_cannot_disappear_from_the_inventory() -> Result<(), String> {
        let fixture = Fixture::new()?;
        fixture.write("lib.rs", "mod first;")?;
        fixture.write("first.rs", "rule_definition!(First);")?;
        let declarations = discover(&fixture.0.join("lib.rs"))?;
        assert_eq!(declarations.len(), 1);
        fixture.write("forgotten.rs", "rule_definition!(Forgotten);")?;
        assert!(discover(&fixture.0.join("lib.rs")).is_err());
        Ok(())
    }

    #[test]
    fn removing_a_generated_registration_fails_the_drift_check() -> Result<(), String> {
        let fixture = Fixture::new()?;
        fixture.write("lib.rs", "mod first;")?;
        fixture.write("first.rs", "rule_definition!(First);")?;
        let expected = registration("fixture", &discover(&fixture.0.join("lib.rs"))?);
        let generated = fixture.0.join("generated_registry.rs");
        update(&generated, &expected, false)?;
        update(&generated, &expected, true)?;
        fixture.write("generated_registry.rs", "pub fn suite() {}")?;
        assert!(update(&generated, &expected, true).is_err());
        Ok(())
    }

    #[test]
    fn declaration_text_in_comments_and_strings_is_not_a_rule() -> Result<(), String> {
        let fixture = Fixture::new()?;
        fixture.write("lib.rs", "// rule_definition!(Ghost);\nconst TEXT: &str = \"rule_definition!(Ghost);\";\nrule_definition!(Real);")?;
        let declarations = discover(&fixture.0.join("lib.rs"))?;
        assert_eq!(declarations.len(), 1);
        assert_eq!(declarations[0].name, "Real");
        fixture.write("lib.rs", "rule_definition!(not a type);")?;
        assert!(discover(&fixture.0.join("lib.rs")).is_err());
        Ok(())
    }
}
