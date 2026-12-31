//! Inline and anchored `DrawingML` pictures, retaining the original encoded image bytes.

use typst_library::diag::{SourceResult, bail};
use typst_library::docx::{DocxFloatElem, FloatWrap};
use typst_library::foundations::{Bytes, Packed, Resolve, Smart, StyleChain};
use typst_library::layout::{Abs, Length, Size, Sizing};
use typst_library::visualize::{
    ExchangeFormat, ImageElem, ImageFit, ImageFormat, RasterFormat, RasterImage,
};
use xmlwriter::XmlWriter;

use crate::encode::escape;

pub(crate) const WP: &str =
    "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing";
pub(crate) const DRAWING: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const PICTURE: &str = "http://schemas.openxmlformats.org/drawingml/2006/picture";

#[derive(Debug, Clone)]
pub(crate) struct Image {
    pub data: Bytes,
    pub extension: &'static str,
    alt: Option<String>,
    /// Extents in English Metric Units.
    width: u32,
    height: u32,
    /// Symmetric horizontal and vertical insets, in thousandths of a percent.
    inset: (u32, u32),
    fit: ImageFit,
    anchor: Option<Anchor>,
}

/// Offsets in signed English Metric Units, relative to the text margin
/// horizontally and the containing paragraph vertically.
#[derive(Debug, Copy, Clone)]
pub(crate) struct Anchor {
    x: i32,
    y: i32,
    wrap: FloatWrap,
}

impl Anchor {
    pub(crate) fn new(
        x: Length,
        y: Length,
        wrap: FloatWrap,
        styles: StyleChain,
        span: typst_syntax::Span,
        element: &str,
    ) -> SourceResult<Self> {
        let offset = |length: Length| -> SourceResult<i32> {
            let emu = (length.resolve(styles).to_pt() * 12_700.).round();
            if !(i32::MIN as f64..=i32::MAX as f64).contains(&emu) {
                bail!(span, "{element} offset is outside the Word coordinate range");
            }
            Ok(emu as i32)
        };
        Ok(Self { x: offset(x)?, y: offset(y)?, wrap })
    }

    pub(crate) fn start(self, w: &mut XmlWriter, id: usize) {
        w.start_element("wp:anchor");
        w.write_attribute("simplePos", "0");
        w.write_attribute("relativeHeight", &id);
        w.write_attribute(
            "behindDoc",
            if self.wrap == FloatWrap::Behind { "1" } else { "0" },
        );
        w.write_attribute("locked", "0");
        w.write_attribute("layoutInCell", "1");
        w.write_attribute("allowOverlap", "1");
        w.start_element("wp:simplePos");
        w.write_attribute("x", "0");
        w.write_attribute("y", "0");
        w.end_element();
        for (name, origin, offset) in
            [("wp:positionH", "margin", self.x), ("wp:positionV", "paragraph", self.y)]
        {
            w.start_element(name);
            w.write_attribute("relativeFrom", origin);
            w.start_element("wp:posOffset");
            w.write_text_fmt(format_args!("{offset}"));
            w.end_element();
            w.end_element();
        }
    }

    pub(crate) fn wrapping(self, w: &mut XmlWriter) {
        match self.wrap {
            FloatWrap::Square => {
                w.start_element("wp:wrapSquare");
                w.write_attribute("wrapText", "bothSides");
            }
            FloatWrap::TopBottom => w.start_element("wp:wrapTopAndBottom"),
            FloatWrap::None | FloatWrap::Behind => w.start_element("wp:wrapNone"),
        }
        w.end_element();
    }
}

pub(crate) fn image(
    elem: &Packed<ImageElem>,
    styles: StyleChain,
    area: Size,
) -> Option<Image> {
    let data = elem.source.derived.data.clone();
    let format = match elem.format.get(styles) {
        Smart::Auto => ExchangeFormat::detect(&data)?,
        Smart::Custom(ImageFormat::Raster(RasterFormat::Exchange(format))) => format,
        Smart::Custom(_) => return None,
    };
    let extension = match format {
        ExchangeFormat::Png => "png",
        ExchangeFormat::Jpg => "jpeg",
        _ => return None,
    };
    let raster = RasterImage::plain(data.clone(), format).ok()?;
    let ratio = f64::from(raster.width()) / f64::from(raster.height());

    let size = |sizing: Sizing, area| match sizing {
        Sizing::Rel(rel) => Some(rel.resolve(styles).relative_to(area).to_pt()),
        Sizing::Auto | Sizing::Fr(_) => None,
    };
    let width = size(elem.width.get(styles).into(), area.x);
    let height = size(elem.height.get(styles), area.y);
    let (width, height) = match (width, height) {
        (Some(w), Some(h)) => (w, h),
        (Some(w), None) => (w, w / ratio),
        (None, Some(h)) => (h * ratio, h),
        (None, None) => {
            let dpi =
                raster.dpi().unwrap_or(typst_library::visualize::Image::DEFAULT_DPI);
            let natural = Abs::inches(f64::from(raster.width()) / dpi);
            let w = natural.to_pt().min(area.x.to_pt()).min(area.y.to_pt() * ratio);
            (w, w / ratio)
        }
    };
    if !(width.is_finite() && height.is_finite() && width > 0. && height > 0.) {
        return None;
    }

    let fit = elem.fit.get(styles);
    let target = width / height;
    let excess = 1. - target.min(ratio) / target.max(ratio);
    let margin = (excess * 50_000.).round().min(49_999.) as u32;
    let inset = if (ratio > target) == (fit == ImageFit::Cover) {
        (margin, 0)
    } else {
        (0, margin)
    };

    Some(Image {
        data,
        extension,
        alt: elem.alt.get_ref(styles).as_ref().map(ToString::to_string),
        width: emu(width),
        height: emu(height),
        inset,
        fit,
        anchor: None,
    })
}

fn emu(points: f64) -> u32 {
    (points * 12_700.).round().clamp(1., i32::MAX as f64) as u32
}

impl Image {
    /// A transparent PNG with its physical dimensions determined by Typst.
    pub fn rendered(png: Vec<u8>, size: Size, alt: Option<String>) -> Self {
        Self {
            data: Bytes::new(png),
            extension: "png",
            alt,
            width: emu(size.x.to_pt()),
            height: emu(size.y.to_pt()),
            inset: (0, 0),
            fit: ImageFit::Stretch,
            anchor: None,
        }
    }

    pub fn anchor(
        &mut self,
        elem: &Packed<DocxFloatElem>,
        styles: StyleChain,
    ) -> SourceResult<()> {
        self.anchor = Some(Anchor::new(
            elem.x.get(styles),
            elem.y.get(styles),
            elem.wrap.get(styles),
            styles,
            elem.span(),
            "docx.float",
        )?);
        Ok(())
    }

    /// Write a drawing inside the current run.
    pub fn write(&self, w: &mut XmlWriter, id: usize, media: usize) {
        let extent = |w: &mut XmlWriter, name: &str| {
            w.start_element(name);
            w.write_attribute("cx", &self.width);
            w.write_attribute("cy", &self.height);
            w.end_element();
        };
        let rect = |w: &mut XmlWriter, name: &str| {
            w.start_element(name);
            w.write_attribute("l", &self.inset.0);
            w.write_attribute("r", &self.inset.0);
            w.write_attribute("t", &self.inset.1);
            w.write_attribute("b", &self.inset.1);
            w.end_element();
        };

        w.start_element("w:drawing");
        w.write_attribute("xmlns:wp", WP);
        w.write_attribute("xmlns:a", DRAWING);
        w.write_attribute("xmlns:pic", PICTURE);
        if let Some(anchor) = self.anchor {
            anchor.start(w, id);
        } else {
            w.start_element("wp:inline");
        }
        extent(w, "wp:extent");
        if let Some(anchor) = self.anchor {
            anchor.wrapping(w);
        }
        w.start_element("wp:docPr");
        w.write_attribute("id", &id);
        w.write_attribute_fmt("name", format_args!("Image {id}"));
        if let Some(alt) = &self.alt {
            w.write_attribute("descr", &escape(alt));
        }
        w.end_element();

        w.start_element("a:graphic");
        w.start_element("a:graphicData");
        w.write_attribute("uri", PICTURE);
        w.start_element("pic:pic");
        w.start_element("pic:nvPicPr");
        w.start_element("pic:cNvPr");
        w.write_attribute("id", &id);
        w.write_attribute_fmt("name", format_args!("image{media}.{}", self.extension));
        w.end_element();
        w.start_element("pic:cNvPicPr");
        w.end_element();
        w.end_element();

        w.start_element("pic:blipFill");
        w.start_element("a:blip");
        w.write_attribute_fmt("r:embed", format_args!("image{media}"));
        w.end_element();
        if self.fit == ImageFit::Cover {
            rect(w, "a:srcRect");
        }
        w.start_element("a:stretch");
        if self.fit == ImageFit::Contain {
            rect(w, "a:fillRect");
        } else {
            w.start_element("a:fillRect");
            w.end_element();
        }
        w.end_element();
        w.end_element();

        w.start_element("pic:spPr");
        w.start_element("a:xfrm");
        w.start_element("a:off");
        w.write_attribute("x", "0");
        w.write_attribute("y", "0");
        w.end_element();
        extent(w, "a:ext");
        w.end_element();
        w.start_element("a:prstGeom");
        w.write_attribute("prst", "rect");
        w.start_element("a:avLst");
        w.end_element();
        w.end_element();
        w.end_element(); // pic:spPr
        w.end_element(); // pic:pic
        w.end_element(); // a:graphicData
        w.end_element(); // a:graphic
        w.end_element(); // wp:inline or wp:anchor
        w.end_element(); // w:drawing
    }
}
