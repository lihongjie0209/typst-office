//! Excel page setup and worksheet-scoped print ranges.
use rust_xlsxwriter::Worksheet;
use typst_library::foundations::{Dict, Value};

use super::{ROWS, Result, address, error};

pub(super) fn apply(ws: &mut Worksheet, spec: &Dict) -> Result<()> {
    let (mut width, mut height, mut scale) = (None, None, None);
    for (key, value) in spec {
        match (key.as_str(), value) {
            ("paper", Value::Str(paper)) => {
                let code = match paper.as_str() {
                    "letter" => 1,
                    "tabloid" => 3,
                    "legal" => 5,
                    "a3" => 8,
                    "a4" => 9,
                    "a5" => 11,
                    _ => return Err(format!("invalid print paper `{paper}`")),
                };
                ws.set_paper_size(code);
            }
            ("orientation", Value::Str(orientation)) => {
                match orientation.as_str() {
                    "portrait" => ws.set_portrait(),
                    "landscape" => ws.set_landscape(),
                    _ => {
                        return Err(format!("invalid print orientation `{orientation}`"));
                    }
                };
            }
            ("area", Value::Str(area)) => {
                // Use the worksheet API to quote sheet names and assign the
                // correct localSheetId to Print_Area and Print_Titles.
                let range = area.as_str();
                let invalid = || format!("invalid print area `{range}`");
                let (start, end) = range.split_once(':').unwrap_or((range, range));
                let (top, left) = address(start).map_err(|_| invalid())?;
                let (bottom, right) = address(end).map_err(|_| invalid())?;
                if top > bottom || left > right {
                    return Err(invalid());
                }
                ws.set_print_area(top as u32, left as u16, bottom as u32, right as u16)
                    .map_err(error)?;
            }
            ("repeat-rows", Value::Str(rows)) => {
                let (first, last) = repeat(rows.as_str(), "repeat-rows", row)?;
                ws.set_repeat_rows(first, last).map_err(error)?;
            }
            ("repeat-columns", Value::Str(cols)) => {
                let (first, last) = repeat(cols.as_str(), "repeat-columns", column)?;
                ws.set_repeat_columns(first, last).map_err(error)?;
            }
            ("fit-width", Value::Int(n)) => {
                width = Some(u16::try_from(*n).map_err(|_| "invalid print fit-width")?);
            }
            ("fit-height", Value::Int(n)) => {
                height = Some(u16::try_from(*n).map_err(|_| "invalid print fit-height")?);
            }
            ("scale", Value::Int(n)) if (10..=400).contains(n) => scale = Some(*n as u16),
            _ => return Err(format!("invalid print {key}")),
        }
    }
    if width.is_some() || height.is_some() {
        if scale.is_some() {
            return Err("cannot combine print scale with fit-width or fit-height".into());
        }
        ws.set_print_fit_to_pages(width.unwrap_or(0), height.unwrap_or(0));
    } else if let Some(percent) = scale {
        ws.set_print_scale(percent);
    }
    Ok(())
}

fn repeat<T: Ord>(
    range: &str,
    key: &str,
    parse: fn(&str) -> Option<T>,
) -> Result<(T, T)> {
    let invalid = || format!("invalid {key} `{range}`");
    let (start, end) = range.split_once(':').unwrap_or((range, range));
    let first = parse(start.strip_prefix('$').unwrap_or(start)).ok_or_else(invalid)?;
    let last = parse(end.strip_prefix('$').unwrap_or(end)).ok_or_else(invalid)?;
    if first > last {
        return Err(invalid());
    }
    Ok((first, last))
}

fn row(s: &str) -> Option<u32> {
    if s.starts_with('0') || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let index = s.parse::<u32>().ok()?;
    (index <= ROWS as u32).then_some(index - 1)
}

fn column(s: &str) -> Option<u16> {
    if s.len() > 3 || !s.bytes().all(|b| b.is_ascii_alphabetic()) {
        return None;
    }
    let (_, col) = address(&format!("{s}1")).ok()?;
    Some(col as u16)
}
