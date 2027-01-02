//! Rasterize a single physical page of the in-memory layout on demand.
use serde_json::{Value, json};
use typst::utils::Scalar;
use typst_layout::PagedDocument;
use typst_render::{PngFormatOptions, RenderOptions};

pub fn sizes(doc: &PagedDocument) -> Value {
    Value::Array(
        doc.pages()
            .iter()
            .map(|page| {
                let size = page.frame.size();
                json!({"widthPt":size.x.to_pt(), "heightPt":size.y.to_pt()})
            })
            .collect(),
    )
}

/// `page` is one-based, `scale` is device pixels per point.
pub fn render(doc: &PagedDocument, page: usize, scale: f32) -> Result<Vec<u8>, String> {
    let page = page
        .checked_sub(1)
        .and_then(|i| doc.pages().get(i))
        .ok_or("page out of range")?;
    if !scale.is_finite() || scale <= 0.0 || scale > 16.0 {
        return Err("invalid raster scale".into());
    }

    // Match typst_render's exact f32 scaling and rounding before allocating.
    // Validate the product as well as each side for extremely long documents.
    let ppi = scale * 72.0;
    let pixels = |pt: f32| (pt * (ppi / 72.0)).round().max(1.0) as u32;
    let size = page.frame.size();
    let (w, h) = (pixels(size.x.to_pt_f32()), pixels(size.y.to_pt_f32()));
    if w > 8192 || h > 8192 || w * h > 14_000_000 {
        return Err("native page exceeds raster limits".into());
    }
    let options = RenderOptions {
        render_bleed: false,
        format: PngFormatOptions { ppi: Some(Scalar::new(f64::from(ppi))) },
    }
    .resolve(&PngFormatOptions::default());
    typst_render::render(page, &options)
        .encode_png()
        .map_err(|err| format!("could not encode page ({err})"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use typst::format::DocumentFormatOptions;
    use typst::foundations::{Content, Smart};
    use typst::layout::{Abs, Frame, Size};
    use typst_layout::Page;

    fn sample() -> PagedDocument {
        let pages = [(72.0, 144.0), (300.0, 150.0), (10_000.0, 1.0), (4000.0, 4000.0)]
            .into_iter()
            .map(|(w, h)| Page {
                frame: Frame::soft(Size::new(Abs::pt(w), Abs::pt(h))),
                bleed: Default::default(),
                fill: Smart::Auto,
                numbering: None,
                supplement: Content::empty(),
                number: 1,
            })
            .collect();
        PagedDocument::new(pages, Default::default(), DocumentFormatOptions::new(&[]))
    }

    #[test]
    fn renders_requested_page_with_physical_size_and_scale() {
        let doc = sample();
        assert_eq!(sizes(&doc)[1], json!({"widthPt":300.0, "heightPt":150.0}));
        let png = render(&doc, 2, 1.5).unwrap();
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        assert_eq!(&png[16..20], &450u32.to_be_bytes());
        assert_eq!(&png[20..24], &225u32.to_be_bytes());
    }

    #[test]
    fn rejects_bad_bounds_before_rendering() {
        let doc = sample();
        for page in [0, 5, usize::MAX] {
            assert!(render(&doc, page, 1.0).is_err());
        }
        for scale in [0.0, -1.0, 17.0, f32::NAN, f32::INFINITY] {
            assert!(render(&doc, 1, scale).is_err());
        }
        assert!(render(&doc, 3, 1.0).is_err());
        assert!(render(&doc, 4, 1.0).is_err());
    }
}
