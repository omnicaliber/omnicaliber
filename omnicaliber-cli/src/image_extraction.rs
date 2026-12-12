//! Text reporting for images inside binary documents.
use std::{io::Write as _, path::Path};

pub(super) fn render_details(
    path: &Path,
    details: &serde_json::Value,
    planned: bool,
    output: &mut Vec<u8>,
) -> Result<(), String> {
    if let Some(runs) = details["runs"].as_array() {
        for details in runs {
            render_details(path, details, planned, output)?;
        }
    } else if let Some(images) = details["images"].as_array() {
        writeln!(output, "{}: {}: {} extracted image occurrences; coverage {}; excludes content outside this extraction scope{}",
            path.display(), details["method"].as_str().unwrap_or("extraction"), images.len(), details["coverage"],
            if planned { "; model checks planned only" } else { "" }).map_err(|error| error.to_string())?;
        for image in images.iter().filter(|image| image["skipped"] == true) {
            writeln!(
                output,
                "{}: {}: visual rule skipped by type requirement; classification {}",
                path.display(),
                image["location"],
                image["facets"]
            )
            .map_err(|error| error.to_string())?;
        }
    }
    Ok(())
}
