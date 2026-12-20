//! CommonMark structure tied to an immutable, borrowed UTF-8 source snapshot.
//!
//! Spans are half-open byte ranges. Semantic text can differ from its source
//! (entities, escapes, code normalization); never derive edit offsets from it.
//!
//! ```
//! use omnicaliber_core::artifacts::markdown::{Document, NodeKind};
//! let document = Document::parse("# Hello *world*\n");
//! let heading = document.children(document.root()).next().unwrap();
//! assert!(matches!(heading.kind(), NodeKind::Heading(1)));
//! assert_eq!(document.source_text(heading.span()), Some("# Hello *world*\n"));
//! ```

#[cfg_attr(target_arch = "wasm32", path = "browser_process.rs")]
mod adapter_process;
pub mod runtime_time;

pub mod accounting;
pub mod artifacts;
pub mod audio;
#[cfg(not(target_arch = "wasm32"))]
pub mod cache_diagnostics;
#[cfg(not(target_arch = "wasm32"))]
pub mod cache_directory;
pub mod cancellation;
pub mod claims;
pub mod classify;
pub mod config;
#[cfg(not(target_arch = "wasm32"))]
pub mod decision_cache;
#[cfg(not(target_arch = "wasm32"))]
pub mod decision_cassette;
#[cfg(not(target_arch = "wasm32"))]
mod decision_trace;
pub mod decisions;
pub mod describe;
#[cfg(not(target_arch = "wasm32"))]
pub mod document_review;
#[cfg(not(target_arch = "wasm32"))]
pub mod docx;
pub mod execution;
pub mod extractors;
pub mod facet;
pub mod finding_management;
pub mod formats;
#[cfg(not(target_arch = "wasm32"))]
pub mod generation;
pub mod image_extraction;
pub mod issue_state;
pub mod ocr;
pub mod ordering;
#[cfg(not(target_arch = "wasm32"))]
pub mod pdf_text;
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        dead_code,
        reason = "the browser build reads plugin data but runs no plugin"
    )
)]
pub mod plugins;
#[cfg(not(target_arch = "wasm32"))]
pub mod process_groups;
#[cfg(not(target_arch = "wasm32"))]
pub mod proposals;
pub mod references;
pub mod registry;
pub mod relationships;
pub mod reporting;
pub mod retrieval;
pub mod rule_definition;
pub mod rule_id;
pub mod rule_services;
pub mod rules;
pub mod semantic;
pub mod severity;
pub mod texts;
#[cfg(not(target_arch = "wasm32"))]
pub mod view_cache;

pub use severity::Severity;

#[cfg(not(target_arch = "wasm32"))]
pub mod url_fetch;
pub mod visual;

#[cfg(test)]
fn test_registry() -> &'static rule_definition::Registry {
    static REGISTRY: std::sync::OnceLock<rule_definition::Registry> = std::sync::OnceLock::new();
    REGISTRY.get_or_init(|| {
        rule_definition::Registry::new(rules::suite())
            .unwrap_or_else(|error| panic!("invalid test suites: {error}"))
    })
}
