//! First-party structured, document, image, and semantic rule definitions.
mod acronym_expansion;
mod ai_generated_image;
mod ai_generated_prose;
mod approved_source;
mod date_interval;
mod email_address_policy;
mod email_address_valid;
mod email_body_required;
mod email_broken_cid;
mod email_img_alt;
mod email_placeholder_link;
mod email_plain_text_alternative;
mod email_recipient_required;
mod email_sender_required;
mod email_subject_required;
mod email_unique_headers;
mod email_unresolved_template;
pub mod evaluation;
mod fact_check;
mod front_matter_schema;
mod front_matter_truncated_value;
mod generated_registry;
mod heading_increment;
mod html_description_length;
mod html_description_required;
mod html_description_single;
mod html_img_alt;
mod html_placeholder_link;
mod html_title_length;
mod html_title_required;
mod html_title_single;
mod image_alt_decision_model;
mod image_visual_decision_model;
mod json_schema;
mod link_text_matches_destination;
mod max_lines;
mod numeric_bound;
mod pdf_covered_text;
mod pdf_no_embedded_files;
mod pdf_title_required;
mod pdf_unapplied_redaction;
mod preferred_terms;
mod prose_placeholder;
mod references_exist;
mod required_sections;
mod schema_document;
mod svg_aspect_ratio;
mod svg_unique_ids;
mod svg_viewbox;
mod svg_visual_decision_model;
mod ubiquitous_language_decision_model;
mod unique_values;
mod url_reachability;

pub use acronym_expansion::build as acronym_expansion;
pub use date_interval::build as date_interval;
pub use email_address_policy::{
    Options as EmailAddressPolicyOptions, build as email_address_policy,
};
pub use email_address_valid::build as email_address_valid;
pub use email_body_required::build as email_body_required;
pub use email_broken_cid::build as email_broken_cid;
pub use email_img_alt::build as email_img_alt;
pub use email_placeholder_link::build as email_placeholder_link;
pub use email_plain_text_alternative::build as email_plain_text_alternative;
pub use email_recipient_required::build as email_recipient_required;
pub use email_sender_required::build as email_sender_required;
pub use email_subject_required::build as email_subject_required;
pub use email_unique_headers::build as email_unique_headers;
pub use email_unresolved_template::build as email_unresolved_template;
pub use fact_check::build as fact_check;
pub use front_matter_schema::build as front_matter_schema;
pub use front_matter_truncated_value::build as front_matter_truncated_value;
pub use heading_increment::build as heading_increment;
pub use html_description_length::build as html_description_length;
pub use html_description_required::build as html_description_required;
pub use html_description_single::build as html_description_single;
pub use html_img_alt::build as html_img_alt;
pub use html_placeholder_link::build as html_placeholder_link;
pub use html_title_length::build as html_title_length;
pub use html_title_required::build as html_title_required;
pub use html_title_single::build as html_title_single;
pub use image_alt_decision_model::build as image_alt_decision_model;
pub use image_visual_decision_model::build as image_visual_decision_model;
pub use json_schema::build as json_schema;
pub use max_lines::build as max_lines;
pub use numeric_bound::build as numeric_bound;
pub use pdf_covered_text::build as pdf_covered_text;
pub use pdf_no_embedded_files::build as pdf_no_embedded_files;
pub use pdf_title_required::build as pdf_title_required;
pub use pdf_unapplied_redaction::build as pdf_unapplied_redaction;
pub use preferred_terms::PreferredTermsOptions;
pub use prose_placeholder::build as prose_placeholder;
pub use references_exist::build as references_exist;
pub use required_sections::build as required_sections;
pub use svg_aspect_ratio::build as svg_aspect_ratio;
pub use svg_unique_ids::build as svg_unique_ids;
pub use svg_viewbox::build as svg_viewbox;
pub use svg_visual_decision_model::build as svg_visual_decision_model;
pub use ubiquitous_language_decision_model::build as ubiquitous_language_decision_model;
pub use unique_values::build as unique_values;
pub use url_reachability::build as url_reachability;

/// Compose this package's target-neutral definitions.
#[must_use]
pub fn suite() -> Vec<omnicaliber_core::rule_definition::Descriptor> {
    generated_registry::suite()
}
