//! Record glyph geometry and inspect subsequent rectangle fills in drawing order.
use super::{Observation, ObservationKind};
use hayro_interpret::{
    BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps,
    InterpreterCache, InterpreterSettings, Paint, RenderContent, SoftMask,
    font::{Glyph, GlyphRun},
    hayro_syntax::{
        Pdf,
        content::{TypedIter, ops::TypedInstruction},
        object::{Dict, Name},
        page::{Page, Resources},
    },
    interpret_page,
    kurbo::{Affine, BezPath, PathEl, Point, Rect, Shape},
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

pub(super) fn inspect(
    pdf: &Pdf,
    page: &Page<'_>,
    number: usize,
    observations: &mut Vec<Observation>,
) -> Result<(), String> {
    validate_resources(
        page.typed_operations(),
        page.resources(),
        0,
        &mut WorkBudget {
            operations: 100_000,
            forms: 4096,
        },
    )?;
    if page.raw().contains_key(b"Contents") && page.page_stream().is_none() {
        return Err(format!(
            "PDF inspection failed on page {number}: unreadable content stream"
        ));
    }
    let warned = Arc::new(AtomicBool::new(false));
    let flag = warned.clone();
    let settings = InterpreterSettings {
        render_content: RenderContent::PAGE,
        warning_sink: Arc::new(move |_| {
            flag.store(true, Ordering::Relaxed);
        }),
        ..InterpreterSettings::default()
    };
    let cache = InterpreterCache::new();
    let bounds = page.media_box();
    let mut context = Context::new(
        Affine::IDENTITY,
        Rect::new(bounds.x0, bounds.y0, bounds.x1, bounds.y1),
        &cache,
        pdf.xref(),
        settings,
    );
    let mut device = Inspector::default();
    interpret_page(page, &mut context, &mut device);
    if warned.load(Ordering::Relaxed) || device.unsupported_font {
        return Err(format!(
            "PDF inspection incomplete on page {number}: unsupported font or interpretation warning"
        ));
    }
    for bounds in device.covers {
        observations.push(Observation {
            kind: ObservationKind::CoveredText,
            page: Some(number), bounds: Some([bounds.x0, bounds.y0, bounds.x1, bounds.y1]),
            message: format!("page {number}: retained text beneath a later opaque dark rectangle at [{}, {}, {}, {}]; review possible unsafe redaction", bounds.x0, bounds.y0, bounds.x1, bounds.y1),
        });
    }
    Ok(())
}

struct WorkBudget {
    operations: usize,
    forms: usize,
}

// Hayro tolerates missing resource names; reject those instead of dropping text.
fn validate_resources(
    mut operations: TypedIter<'_>,
    resources: &Resources<'_>,
    depth: usize,
    budget: &mut WorkBudget,
) -> Result<(), String> {
    if depth >= 32 {
        return Err("PDF form nesting exceeds inspection limit".into());
    }
    while let Some(operation) = operations.next() {
        budget.operations = budget
            .operations
            .checked_sub(1)
            .ok_or("PDF expanded operation count exceeds inspection limit")?;
        match operation {
            TypedInstruction::TextFont(font) if resources.get_font(font.0).is_none() => {
                return Err("PDF text references an undefined font".into());
            }
            TypedInstruction::XObject(object) => {
                let stream = resources
                    .get_x_object(object.0)
                    .ok_or("PDF content references an undefined XObject")?;
                if stream
                    .dict()
                    .get::<Name<'_>>(b"Subtype")
                    .is_some_and(|name| name.as_ref() == b"Form")
                {
                    // Count every invocation, including repeated references, before
                    // interpretation can expand a small shared graph exponentially.
                    budget.forms = budget
                        .forms
                        .checked_sub(1)
                        .ok_or("PDF expanded Form count exceeds inspection limit")?;
                    let bounds = stream
                        .dict()
                        .get::<[f32; 4]>(b"BBox")
                        .ok_or("PDF Form has no valid BBox")?;
                    if bounds.iter().any(|value| !value.is_finite()) {
                        return Err("PDF Form has nonfinite BBox coordinates".into());
                    }
                    let data = stream
                        .decoded_data()
                        .map_err(|_| "PDF form content cannot be decoded")?;
                    let own_resources = stream
                        .dict()
                        .get::<Dict<'_>>(b"Resources")
                        .map(Resources::new);
                    validate_resources(
                        TypedIter::new(&data),
                        own_resources.as_ref().unwrap_or(resources),
                        depth + 1,
                        budget,
                    )?;
                }
            }
            _ => {}
        }
    }
    Ok(())
}

#[derive(Default)]
struct Inspector {
    glyphs: Vec<Rect>,
    covers: Vec<Rect>,
    clips: Vec<Option<Rect>>,
    groups: Vec<Option<f32>>,
    unsupported_font: bool,
}
impl Device<'_> for Inspector {
    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'_>, _: &DrawMode) {}

    fn draw_rect(&mut self, rect: &Rect, props: DrawProps<'_>, mode: &DrawMode) {
        if !matches!(mode, DrawMode::Fill(_) | DrawMode::FillAndStroke(_, _))
            || props.soft_mask.is_some()
            || props.blend_mode != BlendMode::Normal
            || self.groups.iter().any(Option::is_none)
            || self.clips.iter().any(Option::is_none)
        {
            return;
        }
        let Paint::Color(color) = props.paint else {
            return;
        };
        let [r, g, b, alpha] = color.to_rgba().components();
        if r > 0.05
            || g > 0.05
            || b > 0.05
            || alpha * self.groups.iter().flatten().product::<f32>() < 0.99
        {
            return;
        }
        if !props.transform.determinant().is_finite()
            || props.transform.determinant().abs() < f64::EPSILON
        {
            return;
        }
        let inverse = props.transform.inverse();
        let covered = self.glyphs.iter().any(|glyph| {
            corners(*glyph).into_iter().all(|point| {
                rect.contains(inverse * point)
                    && self.clips.iter().flatten().all(|clip| clip.contains(point))
            })
        });
        if covered {
            self.covers.push(props.transform.transform_rect_bbox(*rect));
        }
    }

    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, '_>, props: DrawProps<'_>, _: &DrawMode) {
        for glyph in run.glyphs() {
            let Glyph::Outline(outline) = &**glyph else {
                self.unsupported_font = true;
                continue;
            };
            let path = outline.outline();
            if path.is_empty() {
                continue;
            }
            let bounds = (props.transform * glyph.transform() * path).bounding_box();
            if bounds.area() > 0.0
                && [bounds.x0, bounds.y0, bounds.x1, bounds.y1]
                    .iter()
                    .all(|v| v.is_finite())
            {
                self.glyphs.push(bounds);
            }
        }
    }

    fn push_clip_path(&mut self, clip: &ClipPath) {
        // Bounds alone cannot describe holes or curved clips. Skip covers under those.
        self.clips.push(rectangular_clip(&clip.path));
    }
    fn pop_clip(&mut self) {
        self.clips.pop();
    }
    fn push_transparency_group(
        &mut self,
        opacity: f32,
        mask: Option<SoftMask<'_>>,
        blend: BlendMode,
        _isolated: bool,
        _knockout: bool,
    ) {
        self.groups
            .push((mask.is_none() && blend == BlendMode::Normal).then_some(opacity));
    }
    fn pop_transparency_group(&mut self) {
        self.groups.pop();
    }
    fn draw_image(&mut self, _: Image<'_, '_>, _: ImageDrawProps<'_>) {}
}

fn corners(rect: Rect) -> [Point; 4] {
    [
        Point::new(rect.x0, rect.y0),
        Point::new(rect.x1, rect.y0),
        Point::new(rect.x1, rect.y1),
        Point::new(rect.x0, rect.y1),
    ]
}

#[allow(
    clippy::float_cmp,
    reason = "only exact axis-aligned clips establish containment"
)]
fn rectangular_clip(path: &BezPath) -> Option<Rect> {
    let points = match path.elements() {
        [
            PathEl::MoveTo(a),
            PathEl::LineTo(b),
            PathEl::LineTo(c),
            PathEl::LineTo(d),
            PathEl::ClosePath,
        ] => [*a, *b, *c, *d],
        _ => return None,
    };
    let bounds = path.bounding_box();
    let expected = corners(bounds);
    if points.iter().all(|point| expected.contains(point))
        && (0..4).all(|i| {
            points[i] != points[(i + 1) % 4]
                && (points[i].x == points[(i + 1) % 4].x || points[i].y == points[(i + 1) % 4].y)
        })
    {
        Some(bounds)
    } else {
        None
    }
}
