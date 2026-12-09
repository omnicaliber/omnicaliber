//! A runnable version-1 extraction command backed by the public Rust capability.
use base64::Engine as _;
use omnicaliber_core::image_extraction::{
    CommandImage, CommandOutput, Docx, Format, ImageExtractor, Poppler,
};
use std::io::Read as _;

fn main() -> Result<(), String> {
    let arguments: Vec<_> = std::env::args().skip(1).collect();
    let format = match arguments.as_slice() {
        [flag, format] if flag == "--format" && format == "pdf" => Format::Pdf,
        [flag, format] if flag == "--format" && format == "docx" => Format::Docx,
        _ => return Err("usage: image-extractor --format pdf|docx".into()),
    };
    let mut bytes = Vec::new();
    std::io::stdin()
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    let backend: Box<dyn ImageExtractor> = match format {
        Format::Pdf => Box::new(Poppler::default()),
        Format::Docx => Box::new(Docx),
    };
    let extraction = backend.extract(&bytes, format)?;
    let response = CommandOutput {
        version: 1,
        method: extraction.method,
        coverage: extraction.coverage,
        images: extraction
            .images
            .into_iter()
            .map(|image| CommandImage {
                data_base64: base64::engine::general_purpose::STANDARD.encode(image.png),
                location: image.location,
            })
            .collect(),
        errors: extraction.errors,
    };
    serde_json::to_writer(std::io::stdout().lock(), &response).map_err(|e| e.to_string())
}
