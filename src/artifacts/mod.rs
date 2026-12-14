//! Artifact-specific representations and analysis capabilities.
//! Loading belongs to the host; each representation preserves its source snapshot.
pub mod audio;
pub mod declarations;
pub mod email;
pub mod email_addresses;
pub mod evidence;
pub mod headings;
pub mod html;
pub mod image;
pub mod mapped_text;
pub mod markdown;
pub mod pdf;
pub mod prose;
pub mod revisions;
pub mod scopes;
pub mod structured;
pub mod svg;
pub mod text;
pub mod website;
