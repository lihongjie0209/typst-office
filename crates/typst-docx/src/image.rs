//! Inline `DrawingML` pictures, retaining the original encoded image bytes.

use typst_library::foundations::{Bytes, Packed, Resolve, Smart, StyleChain};
use typst_library::layout::{Abs, Size, Sizing};
use typst_library::visualize::{
    ExchangeFormat, ImageElem, ImageFit, ImageFormat, RasterFormat, RasterImage,
};
use xmlwriter::XmlWriter;

use crate::encode::escape;

const WP: &str = "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing";
const DRAWING: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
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
}

pub(crate) fn image(elem: &Packed<ImageElem>, styles: StyleChain) -> Option<Image> {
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

    // Word resolves nested layout when the file opens. Use the page text
    // area as the reference for relative dimensions and intrinsic bounds.
    let area = crate::page::Page::new(styles).area();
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
        }
    }

    /// Write an inline drawing inside the current run.
    pub fn write(&self, w: &mut XmlWriter, id: usize) {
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
        w.start_element("wp:inline");
        extent(w, "wp:extent");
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
        w.write_attribute_fmt("name", format_args!("image{id}.{}", self.extension));
        w.end_element();
        w.start_element("pic:cNvPicPr");
        w.end_element();
        w.end_element();

        w.start_element("pic:blipFill");
        w.start_element("a:blip");
        w.write_attribute_fmt("r:embed", format_args!("image{id}"));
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
        w.end_element(); // wp:inline
        w.end_element(); // w:drawing
    }
}
