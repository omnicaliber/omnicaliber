//! Decoded PNG inputs, visual results, and offline SVG rendering.
use crate::artifacts::{svg::Document, text::TextSource};

/// Render a static SVG on a white 1024-square canvas, preserving its aspect ratio.
/// Supply a font database explicitly to make rendering reproducible across hosts.
/// External images, embedded images, scripts, and foreignObject are unsupported.
///
/// # Errors
/// Rejects unsupported content, invalid dimensions, missing fonts for text,
/// and rendering or PNG encoding failures.
pub fn render_svg(
    document: &Document<'_>,
    fonts: resvg::usvg::fontdb::Database,
) -> Result<Vec<u8>, String> {
    for node in document
        .tree()
        .descendants()
        .filter(roxmltree::Node::is_element)
    {
        if matches!(
            node.tag_name().name(),
            "image"
                | "feImage"
                | "foreignObject"
                | "script"
                | "animate"
                | "animateMotion"
                | "animateTransform"
                | "set"
        ) {
            return Err("SVG visual checks require static SVG without images, scripts, animation, or foreignObject".into());
        }
        if node.tag_name().name() != "a"
            && node
                .attributes()
                .any(|attribute| attribute.name() == "href" && !attribute.value().starts_with('#'))
        {
            return Err("SVG visual checks do not resolve external resource references".into());
        }
        if node.has_tag_name((crate::artifacts::svg::NAMESPACE, "text")) && fonts.is_empty() {
            return Err("SVG visual checks need installed fonts to render text".into());
        }
    }
    let mut options = resvg::usvg::Options::default();
    options.image_href_resolver.resolve_string = Box::new(|_, _| None);
    options.image_href_resolver.resolve_data = Box::new(|_, _, _| None);
    options.fontdb = std::sync::Arc::new(fonts);
    let tree = resvg::usvg::Tree::from_str(document.source(), &options)
        .map_err(|error| format!("cannot render SVG: {error}"))?;
    let size = tree.size();
    let scale = (1024.0 / size.width()).min(1024.0 / size.height());
    if !scale.is_finite() || scale <= 0.0 {
        return Err("SVG dimensions cannot be fitted to the canvas".into());
    }
    let fitted = resvg::usvg::Size::from_wh(size.width() * scale, size.height() * scale)
        .ok_or("SVG dimensions cannot be fitted to the canvas")?
        .to_int_size();
    let mut drawing = resvg::tiny_skia::Pixmap::new(fitted.width(), fitted.height())
        .ok_or("cannot allocate SVG drawing")?;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(scale, scale),
        &mut drawing.as_mut(),
    );
    let mut pixmap =
        resvg::tiny_skia::Pixmap::new(1024, 1024).ok_or("cannot allocate SVG canvas")?;
    pixmap.fill(resvg::tiny_skia::Color::WHITE);
    pixmap.draw_pixmap(
        i32::try_from((1024 - fitted.width()) / 2).map_err(|_| "invalid drawing width")?,
        i32::try_from((1024 - fitted.height()) / 2).map_err(|_| "invalid drawing height")?,
        drawing.as_ref(),
        &resvg::tiny_skia::PixmapPaint::default(),
        resvg::tiny_skia::Transform::identity(),
        None,
    );
    pixmap
        .encode_png()
        .map_err(|error| format!("cannot encode SVG render: {error}"))
}

/// A decoded PNG snapshot for visual rules, independent of OCR and source markup.
/// Hosts can supply a photograph, illustration, or browser screenshot.
pub struct Image {
    png: Vec<u8>,
    width: u32,
    height: u32,
}

impl Image {
    /// Validate a PNG and retain the original encoded pixels.
    ///
    /// # Errors
    /// Rejects unsupported or malformed images. JPEG is not supported by this
    /// initial visual adapter; JPEG OCR remains available separately.
    pub fn from_png(bytes: Vec<u8>) -> Result<Self, String> {
        let decoded = resvg::tiny_skia::Pixmap::decode_png(&bytes)
            .map_err(|error| format!("visual checks require a decodable PNG: {error}"))?;
        Ok(Self {
            width: decoded.width(),
            height: decoded.height(),
            png: bytes,
        })
    }

    /// Original encoded PNG pixels for provider preparation.
    #[must_use]
    pub fn png(&self) -> &[u8] {
        &self.png
    }

    /// Original pixel dimensions, before any provider-side scaling.
    #[must_use]
    pub const fn dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }
}

/// A visual judgment anchored to the whole image, never a fabricated text span.
#[derive(Clone, Debug)]
pub struct VisualFinding {
    /// Exact original PNG content identity; bounds describe the whole artifact.
    pub snapshot: crate::artifacts::evidence::Snapshot,

    /// Stable policy identifier.
    pub rule_id: crate::rule_id::RuleId,
    /// Rule-owned explanation of the judged condition.
    pub description: String,
    /// Visible defect being judged.
    pub finding_code: &'static str,
    /// Uncalibrated model probability, not certainty or an authorship score.
    pub probability: f64,
    /// Original image extent. No localized defect box is claimed.
    pub bounds: crate::artifacts::image::BoundingBox,
}
