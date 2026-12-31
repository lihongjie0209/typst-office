//! Structured Excel tables. Keep the column order independent of dictionary
//! iteration order, and use the ordinary cell writer for all record values.
use std::collections::HashSet;
use std::ops::Range;

use rust_xlsxwriter::{Format, Table, TableColumn, TableFunction, Worksheet, check_name};
use typst_library::foundations::{Dict, Value, dict};

use super::{
    Budget, COLS, MAX_CELLS, ROWS, Result, address, check_text, error, write_cell,
};

pub(super) fn write(
    ws: &mut Worksheet,
    spec: &Dict,
    budget: &mut Budget,
    sources: &mut HashSet<(usize, usize)>,
    occupied: &[Vec<Range<usize>>],
) -> Result<()> {
    let (Ok(Value::Str(name)), Ok(Value::Array(data)), Ok(Value::Array(columns))) =
        (spec.get("name"), spec.get("data"), spec.get("columns"))
    else {
        return Err("expected a table with name, data and columns".into());
    };
    let (top, left) = match spec.get("at") {
        Ok(Value::Str(at)) => address(at.as_str())
            .map_err(|_| format!("invalid table cell reference `{at}`"))?,
        Ok(_) => return Err("expected a string for table anchor".into()),
        Err(_) => (0, 0),
    };
    if spec.len() != 3 + usize::from(spec.contains("at")) {
        return Err("unknown table property".into());
    }
    let name = name.as_str();
    if name.encode_utf16().count() > 255
        || !name.starts_with(|c: char| c.is_alphabetic() || c == '_')
        || !name.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '.')
    {
        return Err(format!("invalid table name `{name}`"));
    }
    check_name(name).map_err(|e| format!("invalid table name `{name}`: {e}"))?;
    if !budget.table_names.insert(name.to_lowercase()) {
        return Err(format!("duplicate table name `{name}`"));
    }
    if data.is_empty() || columns.is_empty() {
        return Err("table data and columns must both be nonempty".into());
    }
    if columns.len() > COLS - left || data.len() >= ROWS - top {
        return Err("table exceeds worksheet bounds".into());
    }

    let mut keys = HashSet::new();
    let mut titles = HashSet::new();
    let mut fields = Vec::new();
    let mut definitions = Vec::new();
    let mut totals = false;
    for (index, column) in columns.iter().enumerate() {
        let Value::Dict(props) = column else {
            return Err(format!("expected a dictionary for table column {}", index + 1));
        };
        let Ok(Value::Str(key)) = props.get("key") else {
            return Err(format!("missing key for table column {}", index + 1));
        };
        let key = key.as_str();
        if key.trim().is_empty() || !keys.insert(key) {
            return Err(format!("empty or duplicate table column key `{key}`"));
        }
        let mut title = key;
        let mut format = None;
        let mut definition = TableColumn::new();
        for (property, value) in props {
            match (property.as_str(), value) {
                ("key", _) => {}
                ("title", Value::Str(s)) => title = s.as_str(),
                ("format", Value::Str(s))
                    if !s.is_empty() && s.encode_utf16().count() <= 255 =>
                {
                    check_text(s.as_str())?;
                    format = Some(s);
                    definition =
                        definition.set_format(Format::new().set_num_format(s.as_str()));
                }
                ("total", Value::Str(s)) => {
                    totals = true;
                    definition = definition.set_total_function(match s.as_str() {
                        "sum" => TableFunction::Sum,
                        "average" => TableFunction::Average,
                        "count" => TableFunction::Count,
                        "count-numbers" => TableFunction::CountNumbers,
                        "min" => TableFunction::Min,
                        "max" => TableFunction::Max,
                        "std-dev" => TableFunction::StdDev,
                        "var" => TableFunction::Var,
                        _ => {
                            return Err(format!(
                                "unsupported table total `{s}` for `{key}`"
                            ));
                        }
                    });
                }
                _ => {
                    return Err(format!(
                        "unknown or invalid table column property `{property}`"
                    ));
                }
            }
        }
        check_text(title)?;
        if title.trim().is_empty()
            || title.chars().any(char::is_control)
            || title.encode_utf16().count() > 255
            || !titles.insert(title.to_lowercase())
        {
            return Err(format!("invalid or duplicate table column title `{title}`"));
        }
        fields.push((key, format));
        definitions.push(definition.set_header(title));
    }

    let height = data.len() + 1 + usize::from(totals);
    let width = fields.len();
    if height > ROWS - top {
        return Err("table total exceeds worksheet bounds".into());
    }
    if width > (MAX_CELLS - budget.cells) / height {
        return Err(format!("workbook exceeds {MAX_CELLS} expanded cells"));
    }
    let bottom = top + height;
    let right = left + width;
    // The writer checks table-to-table overlap. Check positional rows here
    // before a table can overwrite their values, merges, or explicit blanks.
    if !occupied.is_empty() {
        for column in &occupied[left..right] {
            let index = column.partition_point(|range| range.end <= top);
            if column.get(index).is_some_and(|range| range.start < bottom) {
                return Err(format!("table `{name}` overlaps a positional cell"));
            }
        }
    }
    // Resolve chart references by visiting each table cell once, even if
    // the worksheet has many tables sharing the same chart.
    if !sources.is_empty() {
        for row in top..bottom {
            for col in left..right {
                sources.remove(&(row, col));
            }
        }
    }

    // The table writer owns the header and optional totals row.
    budget.cells += width * (height - data.len());
    let mut free = vec![0; width];
    for (index, record) in data.iter().enumerate() {
        let Value::Dict(record) = record else {
            return Err(format!("expected a dictionary for table record {}", index + 1));
        };
        for (col, &(key, format)) in fields.iter().enumerate() {
            let value = record.get(key).map_err(|_| {
                format!("missing key `{key}` in table record {}", index + 1)
            })?;
            let mut props = dict! { "value" => value.clone() };
            if let Some(fmt) = format {
                props.insert("number-format".into(), Value::Str(fmt.clone()));
            }
            write_cell(
                ws,
                top + index + 1,
                left + col,
                &Value::Dict(props),
                &mut free[col..],
                budget,
                false,
            )
            .map_err(|e| format!("table record {}, key `{key}`: {e}", index + 1))?;
        }
    }
    let table = Table::new()
        .set_name(name)
        .set_columns(&definitions)
        .set_total_row(totals)
        .set_autofilter(true);
    ws.add_table(
        top as u32,
        left as u16,
        (bottom - 1) as u32,
        (right - 1) as u16,
        &table,
    )
    .map_err(error)?;
    Ok(())
}
