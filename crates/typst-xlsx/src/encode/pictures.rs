//! Worksheet pictures share the drawing part with native charts.
use std::collections::HashSet;
use std::io::Cursor;

use image::{ImageFormat, ImageReader, Limits};
use rust_xlsxwriter::{Image, Worksheet};
use typst_library::foundations::{Array, Value};

use super::{Dimensions, Result, address, check_text, error};

#[derive(Default)]
pub(super) struct Budget {
    count: usize,
    bytes: usize,
    pixels: u64,
}

pub(super) fn insert(
    ws: &mut Worksheet,
    images: &Array,
    dims: &Dimensions,
    budget: &mut Budget,
) -> Result<()> {
    if images.len() > 128 - budget.count {
        return Err("workbook exceeds 128 images".into());
    }
    budget.count += images.len();
    let mut anchors = HashSet::new();
    for item in images {
        let Value::Dict(spec) = item else {
            return Err("expected an excel.image dictionary".into());
        };
        let (Ok(Value::Bytes(bytes)), Ok(Value::Str(at)), Ok(Value::Str(alt))) =
            (spec.get("data"), spec.get("at"), spec.get("alt"))
        else {
            return Err("expected image data, anchor and alternative text".into());
        };
        if spec.len()
            != 3 + usize::from(spec.contains("width"))
                + usize::from(spec.contains("height"))
        {
            return Err("unknown image property".into());
        }
        let anchor =
            address(at.as_str()).map_err(|_| format!("invalid image anchor `{at}`"))?;
        if !anchors.insert(anchor) {
            return Err(format!("duplicate image anchor `{at}`"));
        }
        let (row, col) = anchor;
        check_text(alt.as_str())?;
        if alt.as_str().encode_utf16().count() > 255
            || alt.as_str().chars().any(char::is_control)
        {
            return Err(
                "image alt text must be at most 255 UTF-16 units without controls".into(),
            );
        }
        let dimension = |key| match spec.get(key) {
            Err(_) => Ok(None),
            Ok(Value::Int(n @ 1..=0x4000)) => Ok(Some(*n as f64)),
            _ => Err(format!("image {key} must be between 1 and 16384 pixels")),
        };
        let width = dimension("width")?;
        let height = dimension("height")?;
        let data = bytes.as_slice();
        if data.len() > 64 * 1024 * 1024 - budget.bytes {
            return Err("workbook exceeds 64 MiB of embedded images".into());
        }
        budget.bytes += data.len();
        let Ok(format @ (ImageFormat::Png | ImageFormat::Jpeg)) =
            image::guess_format(data)
        else {
            return Err("expected a PNG or JPEG image".into());
        };
        let reader = || ImageReader::with_format(Cursor::new(data), format);
        let invalid = |e| format!("invalid image at `{at}`: {e}");
        let (w, h) = reader().into_dimensions().map_err(invalid)?;
        let pixels = u64::from(w) * u64::from(h);
        if pixels > 64_000_000 - budget.pixels {
            return Err("workbook exceeds 64 million source image pixels".into());
        }
        budget.pixels += pixels;
        let (w, h) = (f64::from(w), f64::from(h));
        let (width, height) = match (width, height) {
            (None, None) => (w, h),
            (Some(x), None) => (x, (x * h / w).round().max(1.)),
            (None, Some(y)) => ((y * w / h).round().max(1.), y),
            (Some(x), Some(y)) => (x, y),
        };
        if !(1.0..=16384.).contains(&width) || !(1.0..=16384.).contains(&height) {
            return Err("image dimensions must be between 1 and 16384 pixels".into());
        }
        if !dims.fits(row, col, width as usize, height as usize) {
            return Err(format!("image at `{at}` would extend outside the worksheet"));
        }
        // The writer reads headers only. Reject corrupt pixel data before
        // embedding the original bytes, without retaining decoded bitmaps.
        let mut decoder = reader();
        let mut limits = Limits::default();
        limits.max_alloc = Some(256 * 1024 * 1024);
        decoder.limits(limits);
        decoder.decode().map_err(invalid)?;
        let image = Image::new_from_buffer(data)
            .map_err(error)?
            .set_scale_to_size(width, height, false)
            .set_alt_text(alt.as_str());
        ws.insert_image(row as u32, col as u16, &image).map_err(error)?;
    }
    Ok(())
}
