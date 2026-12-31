//! Excel page setup and worksheet-scoped print ranges.
use rust_xlsxwriter::Worksheet;
use typst_library::foundations::{Array, Dict, Value};

use super::{COLS, ROWS, Result, address, error};

pub(super) fn apply(ws: &mut Worksheet, spec: &Dict) -> Result<()> {
    let (mut width, mut height, mut scale) = (None, None, None);
    let mut manual_breaks = false;
    for (key, value) in spec {
        match (key.as_str(), value) {
            ("header" | "footer", Value::Str(text)) => {
                let text = text.as_str();
                // The writer silently drops overlong strings. Reject them
                // before export, along with unsupported picture fields.
                if text.encode_utf16().count() > 255
                    || text.chars().any(|c| {
                        matches!(c, '\u{fffe}' | '\u{ffff}')
                            || (c < ' ' && !matches!(c, '\t' | '\n' | '\r'))
                    })
                    || text
                        .split("&&")
                        .any(|s| s.contains("&G") || s.contains("&[Picture]"))
                {
                    return Err(format!("invalid print {key}"));
                }
                if key.as_str() == "header" {
                    ws.set_header(text);
                } else {
                    ws.set_footer(text);
                }
            }
            ("margins", settings) => margins(ws, settings)?,
            ("row-breaks" | "column-breaks", Value::Array(indices)) => {
                manual_breaks |= !indices.is_empty();
                page_breaks(ws, key.as_str(), indices)?;
            }
            ("center-horizontally", Value::Bool(enabled)) => {
                ws.set_print_center_horizontally(*enabled);
            }
            ("center-vertically", Value::Bool(enabled)) => {
                ws.set_print_center_vertically(*enabled);
            }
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
        if manual_breaks {
            return Err(
                "cannot combine manual page breaks with fit-width or fit-height".into()
            );
        }
        if scale.is_some() {
            return Err("cannot combine print scale with fit-width or fit-height".into());
        }
        ws.set_print_fit_to_pages(width.unwrap_or(0), height.unwrap_or(0));
    } else if let Some(percent) = scale {
        ws.set_print_scale(percent);
    }
    Ok(())
}

fn margins(ws: &mut Worksheet, settings: &Value) -> Result<()> {
    let inches = |value: &Value| {
        if let Value::Length(length) = value {
            let n = length.abs.to_inches();
            if length.em.get() == 0.0 && n.is_finite() && n >= 0.0 {
                return Ok(n);
            }
        }
        Err("invalid print margin: expected a nonnegative absolute length")
    };

    // Negative values tell the writer to keep the existing margin.
    let mut values = [-1.0; 6];
    if let Value::Dict(sides) = settings {
        let names = ["left", "right", "top", "bottom", "header", "footer"];
        for (side, value) in sides {
            let Some(index) = names.iter().position(|&s| s == side.as_str()) else {
                return Err(format!("invalid print margin `{side}`"));
            };
            values[index] = inches(value)?;
        }
    } else {
        values[..4].fill(inches(settings)?);
    }
    let [left, right, top, bottom, header, footer] = values;
    ws.set_margins(left, right, top, bottom, header, footer);
    Ok(())
}

fn page_breaks(ws: &mut Worksheet, key: &str, indices: &Array) -> Result<()> {
    let rows = key == "row-breaks";
    let limit = if rows { ROWS } else { COLS };
    let invalid = || format!("invalid print {key}");
    // The writer accepts up to 1023 breaks in each direction. In particular
    // reject zero before it can be silently removed by the writer.
    if indices.len() > 1023 {
        return Err(invalid());
    }
    let mut breaks = Vec::with_capacity(indices.len());
    for index in indices {
        let Value::Int(n) = index else { return Err(invalid()) };
        if !(1..limit as i64).contains(n) {
            return Err(invalid());
        }
        breaks.push(*n as u32);
    }
    breaks.sort_unstable();
    if breaks.windows(2).any(|pair| pair[0] == pair[1]) {
        return Err(invalid());
    }
    if rows {
        ws.set_page_breaks(&breaks).map_err(error)?;
    } else {
        ws.set_vertical_page_breaks(&breaks).map_err(error)?;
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
