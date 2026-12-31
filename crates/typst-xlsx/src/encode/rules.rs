//! Native Excel input validation and conditional formatting.
use rust_xlsxwriter::{
    ConditionalFormatCell, ConditionalFormatCellRule, DataValidation, DataValidationRule,
    Format, IntoDataValidationValue, Worksheet,
};
use typst_library::foundations::{Array, Dict, Value};

use super::{Result, address, check_text, color, error, number};

struct Range {
    top: u32,
    left: u16,
    bottom: u32,
    right: u16,
}

impl Range {
    fn parse(spec: &Dict) -> Result<Self> {
        let Ok(Value::Str(range)) = spec.get("range") else {
            return Err("missing or invalid rule range".into());
        };
        let range = range.as_str();
        let invalid = || format!("invalid worksheet rule range `{range}`");
        let (start, end) = range.split_once(':').unwrap_or((range, range));
        let (top, left) = address(start).map_err(|_| invalid())?;
        let (bottom, right) = address(end).map_err(|_| invalid())?;
        if top > bottom || left > right {
            return Err(invalid());
        }
        Ok(Self {
            top: top as u32,
            left: left as u16,
            bottom: bottom as u32,
            right: right as u16,
        })
    }

    fn overlaps(&self, other: &Self) -> bool {
        self.top <= other.bottom
            && other.top <= self.bottom
            && self.left <= other.right
            && other.left <= self.right
    }
}

fn apply(
    specs: &Array,
    count: &mut usize,
    kind: &str,
    mut write: impl FnMut(Range, &Dict) -> Result<()>,
) -> Result<()> {
    if specs.len() > 64_000 - *count {
        return Err("workbook exceeds 64000 validation and conditional rules".into());
    }
    *count += specs.len();
    for (index, spec) in specs.iter().enumerate() {
        let Value::Dict(spec) = spec else {
            return Err(format!("expected an excel.{kind} dictionary at index {index}"));
        };
        Range::parse(spec)
            .and_then(|range| write(range, spec))
            .map_err(|err| format!("{kind} at index {index}: {err}"))?;
    }
    Ok(())
}

pub(super) fn validations(
    ws: &mut Worksheet,
    specs: &Array,
    count: &mut usize,
) -> Result<()> {
    // Bound pairwise overlap checks without expanding whole-column ranges.
    if specs.len() > 4096 {
        return Err("worksheet exceeds 4096 validations".into());
    }
    let mut occupied = Vec::new();
    apply(specs, count, "validation", |r, spec| {
        if occupied.iter().any(|prev| r.overlaps(prev)) {
            return Err("overlapping validation ranges".into());
        }
        let mut choices = None;
        let (mut min, mut max) = (None, None);
        let mut integer = false;
        for (key, value) in spec {
            match (key.as_str(), value) {
                ("range", _) => {}
                ("choices", Value::Array(a)) => choices = Some(a),
                ("min", n) => min = Some(number(n)?),
                ("max", n) => max = Some(number(n)?),
                ("integer", Value::Bool(b)) => integer = *b,
                _ => {
                    return Err(format!(
                        "unknown or invalid validation property `{key}`"
                    ));
                }
            }
        }

        let rule = if let Some(choices) = choices {
            if min.is_some() || max.is_some() || integer {
                return Err("choices cannot be combined with numeric validation".into());
            }
            choice_list(choices)?
        } else if integer {
            let whole = |n: f64| {
                if n.fract() != 0. || n < i32::MIN as f64 || n > i32::MAX as f64 {
                    return Err(
                        "integer validation requires 32-bit integer bounds".to_string()
                    );
                }
                Ok(n as i32)
            };
            DataValidation::new().allow_whole_number(bounds(
                min.map(whole).transpose()?,
                max.map(whole).transpose()?,
            )?)
        } else {
            DataValidation::new().allow_decimal_number(bounds(min, max)?)
        };
        ws.add_data_validation(r.top, r.left, r.bottom, r.right, &rule)
            .map_err(error)?;
        occupied.push(r);
        Ok(())
    })
}

fn bounds<T: IntoDataValidationValue + PartialOrd>(
    min: Option<T>,
    max: Option<T>,
) -> Result<DataValidationRule<T>> {
    match (min, max) {
        (Some(lo), Some(hi)) if lo > hi => Err("min must not exceed max".into()),
        (Some(lo), Some(hi)) => Ok(DataValidationRule::Between(lo, hi)),
        (Some(lo), None) => Ok(DataValidationRule::GreaterThanOrEqualTo(lo)),
        (None, Some(hi)) => Ok(DataValidationRule::LessThanOrEqualTo(hi)),
        (None, None) => Err("expected choices, min or max".into()),
    }
}

fn choice_list(values: &Array) -> Result<DataValidation> {
    if values.is_empty() {
        return Err("validation choices cannot be empty".into());
    }
    let mut list = Vec::new();
    let mut length = 0;
    for value in values {
        let Value::Str(s) = value else {
            return Err("validation choices must be strings".into());
        };
        let s = s.as_str();
        check_text(s)?;
        if s.trim().is_empty() || s.contains(',') || s.chars().any(char::is_control) {
            return Err("expected non-empty choices without commas or controls".into());
        }
        // Excel stores one comma-delimited string with doubled double quotes.
        length += usize::from(!list.is_empty())
            + s.encode_utf16().count()
            + s.matches('"').count();
        if length > 255 {
            return Err(
                "validation choices exceed 255 UTF-16 units including commas".into()
            );
        }
        list.push(s);
    }
    DataValidation::new().allow_list_strings(&list).map_err(error)
}

pub(super) fn conditions(
    ws: &mut Worksheet,
    specs: &Array,
    count: &mut usize,
) -> Result<()> {
    apply(specs, count, "condition", |r, spec| {
        let mut format = Format::new();
        let mut styled = false;
        let mut op = None;
        let mut value = None;
        for (key, prop) in spec {
            match (key.as_str(), prop) {
                ("range", _) => {}
                ("operator", Value::Str(s)) => op = Some(s.as_str()),
                ("value", n) => value = Some(number(n)?),
                ("font-color", c) => {
                    format = format.set_font_color(color(c)?);
                    styled = true;
                }
                ("fill-color", c) => {
                    format = format.set_background_color(color(c)?);
                    styled = true;
                }
                _ => {
                    return Err(format!("unknown or invalid condition property `{key}`"));
                }
            }
        }
        if !styled {
            return Err("condition requires fill-color or font-color".into());
        }
        let n = value.ok_or("missing condition value")?;
        let rule = match op.ok_or("missing condition operator")? {
            "=" | "==" => ConditionalFormatCellRule::EqualTo(n),
            "!=" | "<>" => ConditionalFormatCellRule::NotEqualTo(n),
            ">" => ConditionalFormatCellRule::GreaterThan(n),
            ">=" => ConditionalFormatCellRule::GreaterThanOrEqualTo(n),
            "<" => ConditionalFormatCellRule::LessThan(n),
            "<=" => ConditionalFormatCellRule::LessThanOrEqualTo(n),
            other => return Err(format!("invalid condition operator `{other}`")),
        };
        let condition = ConditionalFormatCell::new().set_rule(rule).set_format(format);
        ws.add_conditional_format(r.top, r.left, r.bottom, r.right, &condition)
            .map_err(error)?;
        Ok(())
    })
}

pub(super) fn styles(
    ws: &mut Worksheet,
    specs: &Array,
    budget: &mut super::Budget,
) -> Result<()> {
    let mut count = 0;
    apply(specs, &mut count, "style", |r, spec| {
        let Ok(Value::Dict(props)) = spec.get("properties") else {
            return Err("expected style properties".into());
        };
        if spec.len() != 2
            || props.is_empty()
            || ["value", "formula", "result", "colspan", "rowspan"]
                .iter()
                .any(|key| props.contains(key))
        {
            return Err("expected only formatting properties in a range style".into());
        }
        let width = usize::from(r.right - r.left) + 1;
        let height = (r.bottom - r.top) as usize + 1;
        if width > (super::MAX_CELLS - budget.cells) / height {
            return Err("style range exceeds workbook cell budget".into());
        }
        let (format, _, _) = super::cell_format(props)?;
        super::register_format(budget, &format)?;
        budget.cells += width * height;
        ws.set_range_format(r.top, r.left, r.bottom, r.right, &format)
            .map_err(error)?;
        for row in r.top..=r.bottom {
            for col in r.left..=r.right {
                budget
                    .defaults
                    .insert((row as usize, usize::from(col)), props.clone());
            }
        }
        Ok(())
    })
}
