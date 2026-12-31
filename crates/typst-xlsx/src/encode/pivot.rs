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
const MAX_MEASURES: usize = 64;

pub(super) struct Measure {
    pub(super) index: usize,
    pub(super) aggregate: String,
    pub(super) caption: String,
}

pub(super) struct Pivot {
    pub(super) source: String,
    pub(super) rows: String,
    pub(super) measures: Vec<Measure>,
    pub(super) filter: Option<usize>,
    pub(super) filter_count: usize,
    pub(super) groups: Vec<(String, Vec<f64>)>,
    pub(super) totals: Vec<f64>,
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

fn operation(aggregate: &str) -> Result<&'static str> {
    match aggregate {
        "count" => Ok("Count"),
        "average" => Ok("Average"),
        "sum" => Ok("Sum"),
        "min" => Ok("Min"),
        "max" => Ok("Max"),
        _ => Err(format!("unsupported pivot aggregate `{aggregate}`")),
    }
}

fn measure_list(
    spec: &Dict,
    labels: &[String],
    seen: &mut HashSet<String>,
    rows: usize,
    filter: Option<usize>,
) -> Result<Vec<Measure>> {
    let default = field(spec, "aggregate")?;
    operation(default)?;
    let values = match spec.get("values") {
        Ok(single @ Value::Str(_)) => std::slice::from_ref(single),
        Ok(Value::Array(items)) => items.as_slice(),
        _ => return Err("expected a pivot column title or an array of measures".into()),
    };
    if values.is_empty() || values.len() > MAX_MEASURES {
        return Err(format!("expected between 1 and {MAX_MEASURES} pivot measures"));
    }
    let mut measures = Vec::with_capacity(values.len());
    for measure in values {
        let (name, aggregate, title) = match measure {
            Value::Str(s) => (s.as_str(), default, None),
            Value::Dict(d) => {
                if d.iter()
                    .any(|(k, _)| !matches!(k.as_str(), "field" | "aggregate" | "title"))
                {
                    return Err("unknown pivot measure property".into());
                }
                let aggregate = if d.contains("aggregate") {
                    field(d, "aggregate")?
                } else {
                    default
                };
                let title = d.contains("title").then(|| field(d, "title")).transpose()?;
                (field(d, "field")?, aggregate, title)
            }
            _ => return Err("expected a pivot measure title or dictionary".into()),
        };
        let index = lookup(labels, name)?;
        if index == rows || Some(index) == filter {
            return Err("pivot rows, filter and values must be different columns".into());
        }
        let function = operation(aggregate)?;
        let caption =
            title.map_or_else(|| format!("{function} of {name}"), str::to_owned);
        check_text(&caption)?;
        if caption.encode_utf16().count() > 255
            || caption.chars().any(char::is_control)
            || !seen.insert(caption.to_lowercase())
        {
            return Err(format!(
                "invalid or duplicate pivot data field caption `{caption}`"
            ));
        }
        measures.push(Measure { index, aggregate: aggregate.into(), caption });
    }
    Ok(measures)
}

fn lookup(labels: &[String], name: &str) -> Result<usize> {
    labels
        .iter()
        .position(|s| s == name)
        .ok_or_else(|| format!("unknown pivot column title `{name}`"))
}

#[derive(Clone, Default)]
struct Summary {
    count: u32,
    sum: f64,
    correction: f64,
}

impl Summary {
    fn add(&mut self, value: f64, aggregate: &str) {
        self.count += 1;
        // Extremes start at the first observation, which may be negative.
        if aggregate == "min" || aggregate == "max" {
            self.sum = if self.count == 1 {
                value
            } else if aggregate == "min" {
                self.sum.min(value)
            } else {
                self.sum.max(value)
            };
            return;
        }
        if aggregate == "count" {
            return;
        }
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
    if sheet.len() != 2 || spec.len() != 4 + usize::from(spec.contains("filter")) {
        return Err("unexpected property on dedicated pivot sheet".into());
    }
    let rows = field(spec, "rows")?;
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
    let group_col = lookup(&labels, rows)?;
    let filter = spec
        .contains("filter")
        .then(|| lookup(&labels, field(spec, "filter")?))
        .transpose()?;
    if filter == Some(group_col) {
        return Err("pivot filter and rows must be different columns".into());
    }
    let measures = measure_list(spec, &labels, &mut seen, group_col, filter)?;
    // Several measures can reuse a single source column. Bound the fanout
    // independently from both the cache size and the final worksheet size.
    if measures.len() > MAX_CELLS / data.len() {
        return Err(format!("pivot exceeds {MAX_CELLS} record-measure pairs"));
    }
    let mut filter_items = HashMap::<String, String>::new();
    let mut index = HashMap::<String, usize>::new();
    let mut summaries = Vec::<(String, Vec<Summary>)>::new();
    let mut grand = vec![Summary::default(); measures.len()];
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
        if let Some(col) = filter {
            let Value::Str(item) = &fields[col] else {
                return Err(format!(
                    "pivot filter column `{}` must contain text",
                    labels[col]
                ));
            };
            let first = filter_items
                .entry(item.as_str().to_lowercase())
                .or_insert_with(|| item.to_string());
            if first.as_str() != item.as_str() {
                return Err(format!(
                    "ambiguous pivot filter labels differing only by case: `{item}`"
                ));
            }
            if filter_items.len() > MAX_GROUPS {
                return Err(format!("pivot exceeds {MAX_GROUPS} filter items"));
            }
        }
        let entry = index.entry(group.as_str().to_lowercase()).or_insert_with(|| {
            let next = summaries.len();
            summaries.push((group.to_string(), vec![Summary::default(); measures.len()]));
            next
        });
        if summaries.len() > MAX_GROUPS {
            return Err(format!("pivot exceeds {MAX_GROUPS} groups"));
        }
        if summaries.len() > MAX_CACHE_CELLS / measures.len() {
            return Err(format!("pivot exceeds {MAX_CACHE_CELLS} group-measure pairs"));
        }
        if summaries[*entry].0 != group.as_str() {
            return Err(format!(
                "ambiguous pivot labels differing only by case: `{group}`"
            ));
        }
        for (j, measure) in measures.iter().enumerate() {
            let Value::Float(value) = fields[measure.index] else {
                return Err(format!(
                    "pivot values column `{}` must be numeric",
                    labels[measure.index]
                ));
            };
            summaries[*entry].1[j].add(value, &measure.aggregate);
            grand[j].add(value, &measure.aggregate);
        }
        records.push(fields);
    }
    let finish = |entries: Vec<Summary>| {
        entries
            .into_iter()
            .zip(&measures)
            .map(|(entry, measure)| entry.finish(&measure.aggregate))
            .collect::<Result<Vec<_>>>()
    };
    let groups = summaries
        .into_iter()
        .map(|(label, summary)| Ok((label, finish(summary)?)))
        .collect::<Result<_>>()?;
    let totals = finish(grand)?;
    Ok(Pivot {
        source: source.into(),
        rows: rows.into(),
        measures,
        filter,
        filter_count: filter_items.len(),
        groups,
        totals,
        labels,
        records,
    })
}

impl Pivot {
    pub(super) fn write(&self, ws: &mut Worksheet, budget: &mut Budget) -> Result<()> {
        let multi = self.measures.len() > 1;
        let cells = (self.measures.len() + 1) * (self.groups.len() + 2)
            + usize::from(multi)
            + 2 * usize::from(self.filter.is_some());
        if cells > MAX_CELLS - budget.cells {
            return Err(format!("workbook exceeds {MAX_CELLS} expanded cells"));
        }
        budget.cells += cells;
        let highlight = Format::new().set_bold().set_background_color(0xD9EAF7_u32);
        register_format(budget, &highlight)?;
        ws.set_column_width(0, 26.).map_err(error)?;
        let mut header = if let Some(col) = self.filter {
            ws.write_string_with_format(0, 0, &self.labels[col], &highlight)
                .map_err(error)?;
            ws.write_string(0, 1, "(All)").map_err(error)?;
            2
        } else {
            0
        };
        // Excel adds a separate column-axis caption for multiple measures.
        if multi {
            ws.write_string_with_format(header, 1, "Values", &highlight)
                .map_err(error)?;
            header += 1;
        }
        ws.write_string_with_format(header, 0, &self.rows, &highlight)
            .map_err(error)?;
        for (i, measure) in self.measures.iter().enumerate() {
            let col = (i + 1) as u16;
            ws.set_column_width(col, 24.).map_err(error)?;
            ws.write_string_with_format(header, col, &measure.caption, &highlight)
                .map_err(error)?;
        }
        for (i, (label, values)) in self.groups.iter().enumerate() {
            let row = header + (i + 1) as u32;
            ws.write_string(row, 0, label).map_err(error)?;
            for (j, value) in values.iter().enumerate() {
                ws.write_number(row, (j + 1) as u16, *value).map_err(error)?;
            }
        }
        let last = header + (self.groups.len() + 1) as u32;
        ws.write_string_with_format(last, 0, "Grand Total", &highlight)
            .map_err(error)?;
        for (i, value) in self.totals.iter().enumerate() {
            ws.write_number_with_format(last, (i + 1) as u16, *value, &highlight)
                .map_err(error)?;
        }
        Ok(())
    }
}
