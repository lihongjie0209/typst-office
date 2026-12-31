//! Isolate graphical content that cannot be represented by native Word runs.

use std::ops::ControlFlow;

use typst_library::diag::{At, SourceResult, bail, warning};
use typst_library::engine::Engine;
use typst_library::foundations::{Content, Smart, StyleChain, Target, TargetElem};
use typst_library::introspection::Locator;
use typst_library::layout::{
    Abs, Axes, BlockBody, BlockElem, BoxElem, Frame, FrameItem, PlaceElem, Point, Rect,
    Region, RotateElem, ScaleElem, SkewElem, Transform,
};
use typst_library::math::EquationElem;
use typst_library::visualize::{
    CircleElem, CurveElem, EllipseElem, ImageElem, LineElem, PolygonElem, RectElem,
    SquareElem,
};
use typst_render::RenderOptions;
use typst_syntax::Span;

use crate::Node;
use crate::image::Image;
use crate::page::Page;

/// Called only after native image and Office Math conversion have declined.
pub fn needed(child: &Content, styles: StyleChain) -> bool {
    // A fixed-height canvas with overlaid objects must be rendered as a
    // unit. Ordinary boxes and paragraphs retain their editable content.
    if let Some(elem) = child.to_packed::<BoxElem>() {
        return !elem.height.get(styles).is_auto()
            && elem.body.get_ref(styles).as_ref().is_some_and(has_placements);
    }
    if let Some(elem) = child.to_packed::<BlockElem>() {
        return !elem.height.get(styles).is_auto()
            && matches!(elem.body.get_ref(styles), Some(BlockBody::Content(body)) if has_placements(body));
    }
    child.is::<EquationElem>()
        || child.is::<ImageElem>()
        || child.is::<LineElem>()
        || child.is::<CurveElem>()
        || child.is::<PolygonElem>()
        || child.is::<RectElem>()
        || child.is::<SquareElem>()
        || child.is::<EllipseElem>()
        || child.is::<CircleElem>()
        || child.is::<RotateElem>()
        || child.is::<ScaleElem>()
        || child.is::<SkewElem>()
}

fn has_placements(body: &Content) -> bool {
    body.traverse(&mut |elem| {
        if elem.is::<PlaceElem>() {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    })
    .is_break()
}

pub fn render(
    engine: &mut Engine,
    child: &Content,
    styles: StyleChain,
    locator: Locator,
) -> SourceResult<Node> {
    let span = child.span();
    let area = Page::new(styles).area();
    if !area.all(|v| v.to_pt().is_finite() && *v > Abs::zero()) {
        bail!(span, "DOCX graphics require a positive, finite page area");
    }

    let target = TargetElem::target.set(Target::Paged).wrap();
    let mut frame = (engine.library.routines.layout_frame)(
        engine,
        child,
        locator,
        styles.chain(&target),
        Region::new(area, Axes::splat(false)),
    )?;

    let options =
        RenderOptions::default().resolve(&typst_render::PngFormatOptions::default());
    let scale = options.format.ppi.v.get() / 72.;
    // Lines can have zero layout height and strokes can extend beyond the
    // layout box. Include the painted extents before allocating the bitmap.
    let bounds = bounds(&frame, Transform::identity(), scale, span)?;
    let size = bounds.size();
    if size.x <= Abs::zero() || size.y <= Abs::zero() {
        bail!(span, "cannot render an empty graphic in DOCX");
    }
    frame.set_size(size);
    frame.translate(-bounds.min);
    let page = typst_layout::Page {
        frame,
        bleed: typst_library::layout::Sides::default(),
        fill: Smart::Custom(None),
        numbering: None,
        supplement: Content::empty(),
        number: 1,
    };
    let png = typst_render::render(&page, &options)
        .encode_png()
        .map_err(|e| format!("could not encode DOCX graphic ({e})"))
        .at(span)?;
    let alt = if let Some(image) = child.to_packed::<ImageElem>() {
        image.alt.get_ref(styles).as_ref().map(ToString::to_string)
    } else {
        let text = child.plain_text();
        (!text.is_empty()).then(|| text.to_string())
    };
    engine.sink.warn(warning!(
        span,
        "{} rendered as a PNG image in DOCX",
        child.elem().name()
    ));
    let image = Node::Image(Image::rendered(png, size, alt));
    if child
        .to_packed::<EquationElem>()
        .is_some_and(|eq| eq.block.get(styles))
    {
        Ok(Node::Paragraph {
            heading: None,
            layout: None,
            style: None,
            body: vec![image],
        })
    } else {
        Ok(image)
    }
}

/// Limit both the output bitmap and any intermediate image textures.
fn check_pixels(width: f64, height: f64, span: Span) -> SourceResult<()> {
    let (w, h) = (width.abs().ceil(), height.abs().ceil());
    if !(w <= 8192. && h <= 8192. && w * h <= 16_777_216.) {
        bail!(span, "graphic is too large to render safely in DOCX");
    }
    Ok(())
}

fn bounds(frame: &Frame, ts: Transform, scale: f64, span: Span) -> SourceResult<Rect> {
    let mut rect = Rect::from_pos_size(Point::zero(), frame.size());
    for &(pos, ref item) in frame.items() {
        let painted = match item {
            FrameItem::Shape(shape, _) => shape.bbox(true),
            FrameItem::Group(group) => {
                let transform = ts.pre_concat(group.transform);
                let inner = bounds(&group.frame, transform, scale, span)?;
                let local = group.clip.as_ref().map_or(inner, |clip| clip.bbox(None));
                let mut transformed = Rect::new(Point::zero(), Point::zero());
                for x in [local.min.x, local.max.x] {
                    for y in [local.min.y, local.max.y] {
                        let p = Point::new(x, y).transform(group.transform);
                        transformed.min = transformed.min.min(p);
                        transformed.max = transformed.max.max(p);
                    }
                }
                transformed
            }
            FrameItem::Image(image, size, _) => {
                // typst-render preserves aspect ratio when sizing its texture.
                let ratio = image.width() / image.height();
                let scale = scale
                    * Point::new(Abs::pt(ts.sx.get()), Abs::pt(ts.ky.get()))
                        .hypot()
                        .to_pt();
                let w = (scale * size.x.to_pt().max(ratio * size.y.to_pt())).ceil();
                check_pixels(w, w / ratio, span)?;
                Rect::from_pos_size(Point::zero(), *size)
            }
            _ => continue,
        };
        rect.min = rect.min.min(pos + painted.min);
        rect.max = rect.max.max(pos + painted.max);
    }
    let size = rect.size();
    check_pixels(size.x.to_pt() * scale, size.y.to_pt() * scale, span)?;
    Ok(rect)
}
