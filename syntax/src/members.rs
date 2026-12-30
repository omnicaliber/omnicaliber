//! Public Rust members whose names the author controls.
use std::{collections::HashMap, ops::Range};
use tree_sitter::Node;

use crate::{Language, Owner, rustdoc};

/// A named struct field or inherent method, without its implementation.
pub struct Member {
    /// Name in the original source.
    pub name: Range<usize>,
    /// Field type or method signature.
    pub context: Range<usize>,
    /// Whether this is a method with a receiver.
    pub is_method: bool,
    /// Outer Rustdoc comments attached to the method, in source order.
    pub documentation: Vec<String>,
}

fn public(node: Node<'_>, source: &str) -> bool {
    node.named_children(&mut node.walk())
        .any(|child| child.kind() == "visibility_modifier" && &source[child.byte_range()] == "pub")
}

fn member(node: Node<'_>, source: &str) -> Option<Member> {
    let owner = node.parent()?.parent()?;
    let method = node.kind() == "function_item";
    let context = if method {
        if owner.kind() != "impl_item" || owner.child_by_field_name("trait").is_some() {
            return None;
        }
        let parameters = node.child_by_field_name("parameters")?;
        if !parameters.named_children(&mut parameters.walk()).any(|p| {
            p.kind() == "self_parameter"
                || (p.kind() == "parameter"
                    && p.child_by_field_name("pattern")
                        .is_some_and(|pattern| pattern.kind() == "self"))
        }) {
            return None;
        }
        node.start_byte()..node.child_by_field_name("body")?.start_byte()
    } else {
        if node.kind() != "field_declaration" || owner.kind() != "struct_item" {
            return None;
        }
        node.child_by_field_name("type")?.byte_range()
    };
    public(node, source).then_some(Member {
        name: node.child_by_field_name("name")?.byte_range(),
        context,
        is_method: method,
        documentation: Vec::new(),
    })
}

/// Read explicit `pub` members without expanding macros or resolving exports.
///
/// # Errors
/// Returns an error when the Rust grammar cannot parse the file.
pub fn rust_members(source: &str) -> Result<Vec<Member>, String> {
    let tree = Language::Rust.parse(source.as_bytes())?;
    if tree.root_node().has_error() {
        return Err("cannot identify members in malformed Rust".into());
    }
    let mut docs = HashMap::<usize, Vec<String>>::new();
    for comment in rustdoc::from_tree(source, &tree)? {
        if let Owner::Item(span) = comment.owner {
            docs.entry(span.start).or_default().push(comment.body);
        }
    }
    let mut members = Vec::new();
    let mut cursor = tree.walk();
    loop {
        let node = cursor.node();
        if let Some(mut item) = member(node, source) {
            if item.is_method {
                item.documentation = docs.remove(&node.start_byte()).unwrap_or_default();
            }
            members.push(item);
        }
        if matches!(
            node.kind(),
            "source_file"
                | "mod_item"
                | "declaration_list"
                | "struct_item"
                | "field_declaration_list"
                | "impl_item"
        ) && cursor.goto_first_child()
        {
            continue;
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                return Ok(members);
            }
        }
    }
}
