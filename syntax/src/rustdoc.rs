//! Associate Rust documentation comments with the items they document.
use crate::{
    DEFAULT_CONTEXT_BYTES, Language,
    comments::{self, is_comment},
};
use std::ops::Range;

/// The syntax a documentation comment documents.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Owner {
    /// Inner documentation (`//!`, `/*!`) at the top of a file documents its module.
    File,
    /// An outer comment's following item, skipping attributes, or the `mod`
    /// item enclosing inner documentation.
    Item(Range<usize>),
}

/// A documentation comment, its Markdown body, and its syntactic owner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Documentation {
    /// Original byte range of the comment, or of a grouped run of line comments.
    pub comment: Range<usize>,
    /// Fragment texts joined by newlines.
    pub body: String,
    /// The documented syntax.
    pub owner: Owner,
}

/// List Rust documentation comments with their syntactic owners. Comments
/// without an owner, such as outer documentation at the end of a file, are omitted.
///
/// # Errors
/// Fails when the source does not parse, because recovered syntax cannot
/// establish ownership.
pub fn rust_documentation(source: &str) -> Result<Vec<Documentation>, String> {
    let tree = Language::Rust.parse(source.as_bytes())?;
    from_tree(source, &tree)
}

pub(crate) fn from_tree(
    source: &str,
    tree: &tree_sitter::Tree,
) -> Result<Vec<Documentation>, String> {
    let extraction = comments::from_tree(source, Ok(tree), DEFAULT_CONTEXT_BYTES);
    if !extraction.errors.is_empty() {
        return Err("source parse failed while binding Rustdoc declarations".into());
    }
    let mut documentation = Vec::new();
    for comment in extraction.comments.iter().filter(|c| c.documentation) {
        let start = comment.span.start;
        let mut node = tree
            .root_node()
            .named_descendant_for_byte_range(start, start + 1);
        while let Some(candidate) = node {
            if is_comment(candidate) {
                break;
            }
            node = candidate.parent();
        }
        let Some(node) = node else { continue };
        let raw = &source.as_bytes()[comment.span.clone()];
        let owner = if raw.starts_with(b"//!") || raw.starts_with(b"/*!") {
            let mut parent = node.parent();
            if parent.is_some_and(|parent| parent.kind() == "source_file") {
                Owner::File
            } else {
                if parent.is_some_and(|parent| parent.kind() == "declaration_list") {
                    parent = parent.and_then(|parent| parent.parent());
                }
                match parent {
                    Some(parent) if parent.kind() == "mod_item" => Owner::Item(parent.byte_range()),
                    _ => continue,
                }
            }
        } else {
            let mut owner = node.next_named_sibling();
            while let Some(candidate) = owner {
                if !is_comment(candidate) && candidate.kind() != "attribute_item" {
                    break;
                }
                owner = candidate.next_named_sibling();
            }
            let Some(owner) = owner else { continue };
            Owner::Item(owner.byte_range())
        };
        documentation.push(Documentation {
            comment: comment.span.clone(),
            body: comment
                .fragments
                .iter()
                .map(|fragment| fragment.text.as_str())
                .collect::<Vec<_>>()
                .join("\n"),
            owner,
        });
    }
    Ok(documentation)
}

#[cfg(test)]
mod tests {
    use super::{Owner, rust_documentation};

    #[test]
    fn attributes_do_not_replace_the_documented_item() -> Result<(), String> {
        let source = "/// See [`Known`].\n#[derive(Clone)]\nstruct Known;\n";
        let item = source.find("struct Known;").unwrap_or_default();
        let [documentation] = rust_documentation(source)?.try_into().map_err(|_| "one")?;
        assert_eq!(documentation.comment.start, 0);
        assert_eq!(documentation.body, "See [`Known`].");
        assert_eq!(
            documentation.owner,
            Owner::Item(item..item + "struct Known;".len())
        );
        Ok(())
    }

    #[test]
    fn inner_docs_bind_to_their_module_or_file() -> Result<(), String> {
        let source = "//! Crate docs.\nmod inner {\n//! Module docs.\nstruct Known;\n}\n";
        let owners: Vec<_> = rust_documentation(source)?
            .into_iter()
            .map(|documentation| documentation.owner)
            .collect();
        let module = source.find("mod inner").unwrap_or_default();
        assert_eq!(owners, [Owner::File, Owner::Item(module..source.len() - 1)]);
        Ok(())
    }

    #[test]
    fn trailing_outer_docs_and_parse_errors_have_no_owner() {
        assert_eq!(rust_documentation("struct A;\n/// Dangling.\n"), Ok(vec![]));
        assert!(rust_documentation("/// Docs.\nfn f( {").is_err());
    }
}
