//! Prepare the pivot cache and its initial worksheet view from the same records.
use std::collections::{HashMap, HashSet};

use rust_xlsxwriter::{Format, Worksheet};
use typst_library::foundations::{Array, Dict, Value};

use super::{
    Budget, COLS, MAX_CELLS, Result, check_text, error, number, register_format,
};

// Typst arrays can share storage. Bound the expanded cache independently of
// the source table's cell budget, including the string data copied to XML.
const MAX_CACHE_CELLS: usize = 500_000;
const MAX_CACHE_BYTES: usize = 16 * 1024 * 1024;
const MAX_GROUPS: usize = 100_000;

pub(super) struct Pivot {
    pub(super) source: String,
    pub(super) rows: String,
    pub(super) values: String,
    pub(super) aggregate: String,
    pub(super) groups: Vec<(String, f64)>,
    pub(super) total: f64,
    pub(super) labels: Vec<String>,
    pub(super) records: Vec<Vec<Value>>,
}

fn field<'a>(spec: &'a Dict, key: &str) -> Result<&'a str> {
    match spec.get(key) {
        Ok(Value::Str(s)) if !s.as_str().trim().is_empty() => Ok(s.as_str()),
        _ => Err(format!("missing or invalid pivot property `{key}`")),
    }
}

fn find_table<'a>(sheets: &'a Array, source: &str) -> Result<&'a Dict> {
    let wanted = source.to_lowercase();
    for sheet in sheets {
        let Value::Dict(sheet) = sheet else { continue };
        let single = sheet.get("table").ok();
        let multiple = match sheet.get("tables") {
            Ok(Value::Array(tables)) => tables.as_slice(),
            _ => &[],
        };
        for candidate in single.into_iter().chain(multiple) {
            if let Value::Dict(table) = candidate
                && let Ok(Value::Str(name)) = table.get("name")
                && name.as_str().to_lowercase() == wanted
            {
                // Duplicate table names are rejected when writing the source sheets.
                return Ok(table);
            }
        }
    }
    Err(format!("unknown pivot source table `{source}`"))
}

#[derive(Default)]
struct Summary {
    count: u32,
    sum: f64,
    correction: f64,
}

impl Summary {
    fn add(&mut self, value: f64) {
        self.count += 1;
        // Compensated summation reduces rounding errors when contributions
        // have very different magnitudes or opposite signs.
        let sum = self.sum + value;
        self.correction += if self.sum.abs() >= value.abs() {
            (self.sum - sum) + value
        } else {
            (value - sum) + self.sum
        };
        self.sum = sum;
    }

    fn finish(self, aggregate: &str) -> Result<f64> {
        let result = match aggregate {
            "count" => f64::from(self.count),
            "average" => (self.sum + self.correction) / f64::from(self.count),
            _ => self.sum + self.correction,
        };
        number(&Value::Float(result)).map_err(|e| format!("invalid pivot total: {e}"))
    }
}

pub(super) fn prepare(sheets: &Array, sheet: &Dict) -> Result<Pivot> {
    let Ok(Value::Dict(spec)) = sheet.get("pivot") else {
        return Err("expected an excel.pivot specification".into());
    };
    if sheet.len() != 2 || spec.len() != 4 {
        return Err("unexpected property on dedicated pivot sheet".into());
    }
    let rows = field(spec, "rows")?;
    let values = field(spec, "values")?;
    let aggregate = field(spec, "aggregate")?;
    if !matches!(aggregate, "sum" | "count" | "average") {
        return Err(format!("unsupported pivot aggregate `{aggregate}`"));
    }
    if rows == values {
        return Err("pivot rows and values must be different columns".into());
    }
    let table = find_table(sheets, field(spec, "source")?)?;
    let source = field(table, "name")?;
    let (Ok(Value::Array(columns)), Ok(Value::Array(data))) =
        (table.get("columns"), table.get("data"))
    else {
        return Err("invalid pivot source table".into());
    };
    if data.is_empty() || columns.is_empty() {
        return Err("pivot source data and columns must be nonempty".into());
    }
    if columns.len() > COLS || data.len() > MAX_CACHE_CELLS / columns.len() {
        return Err(format!(
            "pivot cache exceeds {MAX_CACHE_CELLS} cells or {COLS} columns"
        ));
    }

    let mut labels = Vec::with_capacity(columns.len());
    let mut seen = HashSet::new();
    let mut keys = Vec::with_capacity(columns.len());
    for column in columns {
        let Value::Dict(column) = column else {
            return Err("expected a pivot source column dictionary".into());
        };
        let key = field(column, "key")?;
        let title = if column.contains("title") { field(column, "title")? } else { key };
        check_text(title)?;
        if title.encode_utf16().count() > 255
            || title.chars().any(char::is_control)
            || !seen.insert(title.to_lowercase())
        {
            return Err(format!("invalid or duplicate pivot column title `{title}`"));
        }
        labels.push(title.to_owned());
        keys.push(key);
    }
    let lookup = |name: &str| {
        labels
            .iter()
            .position(|s| s == name)
            .ok_or_else(|| format!("unknown pivot column title `{name}`"))
    };
    let group_col = lookup(rows)?;
    let measure_col = lookup(values)?;
    let mut index = HashMap::<String, usize>::new();
    let mut summaries = Vec::<(String, Summary)>::new();
    let mut grand = Summary::default();
    let mut records: Vec<Vec<Value>> = Vec::with_capacity(data.len());
    let mut bytes = 0;
    for (i, record) in data.iter().enumerate() {
        let n = i + 1;
        let Value::Dict(record) = record else {
            return Err(format!("expected a dictionary for pivot source record {n}"));
        };
        let mut fields = Vec::with_capacity(keys.len());
        for (col, &key) in keys.iter().enumerate() {
            let value = record
                .get(key)
                .map_err(|_| format!("pivot record {n} missing key `{key}`"))?;
            let label = &labels[col];
            let field = match value {
                Value::Str(s) => {
                    check_text(s.as_str())?;
                    if s.as_str().trim().is_empty() || s.chars().any(char::is_control) {
                        return Err(format!(
                            "expected nonempty pivot text at record {n}, column `{label}`"
                        ));
                    }
                    bytes += s.len();
                    if bytes > MAX_CACHE_BYTES {
                        return Err("pivot cache text exceeds 16 MiB".into());
                    }
                    value.clone()
                }
                _ => {
                    Value::Float(number(value).map_err(|e| {
                        format!("pivot record {n}, column `{label}`: {e}")
                    })?)
                }
            };
            if let Some(first) = records.first()
                && first[col].ty() != field.ty()
            {
                return Err(format!(
                    "mixed types in pivot column `{label}` at record {n}"
                ));
            }
            fields.push(field);
        }
        let Value::Str(group) = &fields[group_col] else {
            return Err(format!("pivot rows column `{rows}` must contain text"));
        };
        let Value::Float(value) = fields[measure_col] else {
            return Err(format!("pivot values column `{values}` must be numeric"));
        };
        let entry = index.entry(group.as_str().to_lowercase()).or_insert_with(|| {
            let next = summaries.len();
            summaries.push((group.to_string(), Summary::default()));
            next
        });
        if summaries.len() > MAX_GROUPS {
            return Err(format!("pivot exceeds {MAX_GROUPS} groups"));
        }
        if summaries[*entry].0 != group.as_str() {
            return Err(format!(
                "ambiguous pivot labels differing only by case: `{group}`"
            ));
        }
        summaries[*entry].1.add(value);
        grand.add(value);
        records.push(fields);
    }
    let groups = summaries
        .into_iter()
        .map(|(label, summary)| Ok((label, summary.finish(aggregate)?)))
        .collect::<Result<_>>()?;
    let pivot = Pivot {
        source: source.into(),
        rows: rows.into(),
        values: values.into(),
        aggregate: aggregate.into(),
        groups,
        total: grand.finish(aggregate)?,
        labels,
        records,
    };
    let caption = pivot.caption();
    if caption.encode_utf16().count() > 255 || seen.contains(&caption.to_lowercase()) {
        return Err(format!("invalid or duplicate pivot data field caption `{caption}`"));
    }
    Ok(pivot)
}

impl Pivot {
    pub(super) fn caption(&self) -> String {
        let function = match self.aggregate.as_str() {
            "count" => "Count",
            "average" => "Average",
            _ => "Sum",
        };
        format!("{function} of {}", self.values)
    }

    pub(super) fn write(&self, ws: &mut Worksheet, budget: &mut Budget) -> Result<()> {
        let cells = 2 * (self.groups.len() + 2);
        if cells > MAX_CELLS - budget.cells {
            return Err(format!("workbook exceeds {MAX_CELLS} expanded cells"));
        }
        budget.cells += cells;
        let highlight = Format::new().set_bold().set_background_color(0xD9EAF7_u32);
        register_format(budget, &highlight)?;
        ws.set_column_width(0, 26.).map_err(error)?;
        ws.set_column_width(1, 24.).map_err(error)?;
        ws.write_string_with_format(0, 0, &self.rows, &highlight)
            .map_err(error)?;
        ws.write_string_with_format(0, 1, self.caption(), &highlight)
            .map_err(error)?;
        for (i, (label, value)) in self.groups.iter().enumerate() {
            let row = (i + 1) as u32;
            ws.write_string(row, 0, label).map_err(error)?;
            ws.write_number(row, 1, *value).map_err(error)?;
        }
        let last = (self.groups.len() + 1) as u32;
        ws.write_string_with_format(last, 0, "Grand Total", &highlight)
            .map_err(error)?;
        ws.write_number_with_format(last, 1, self.total, &highlight)
            .map_err(error)?;
        Ok(())
    }
}
