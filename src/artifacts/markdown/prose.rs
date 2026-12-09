use super::ProseView;
use crate::artifacts::prose::ProseBuilder;
use crate::{Document, NodeKind};

pub(super) fn extract(document: &Document<'_>) -> ProseView {
    let mut view = ProseBuilder::new(document.source());
    let mut excluded = Vec::with_capacity(document.nodes().len());
    for node in document.nodes() {
        let blocked = matches!(node.kind(), NodeKind::CodeBlock(_) | NodeKind::HtmlBlock)
            || node.parent().is_some_and(|parent| excluded[parent]);
        excluded.push(blocked);
        if blocked {
            view.separator();
            continue;
        }
        match node.kind() {
            NodeKind::Text(text) if !text.is_empty() => {
                // Markdown parser spans are validated when constructing the snapshot.
                view.push(text, node.span())
                    .unwrap_or_else(|error| panic!("invalid Markdown prose: {error}"));
            }
            NodeKind::Emphasis | NodeKind::Strong | NodeKind::Link(_) | NodeKind::Image(_) => {}
            _ => view.separator(),
        }
    }
    view.finish()
}
