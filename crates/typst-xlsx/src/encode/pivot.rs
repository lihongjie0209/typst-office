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

pub(super) struct Matrix {
    pub(super) row_fields: Vec<usize>,
    pub(super) col_fields: Vec<usize>,
    pub(super) row_keys: Vec<Vec<usize>>,
    pub(super) col_keys: Vec<Vec<usize>>,
    pub(super) counts: Vec<usize>,
    pub(super) header_rows: usize,
    // Each shared text item points to the first record containing it.
    items: Vec<Vec<usize>>,
    // Includes the grand total row and, if grouped by columns, a total column.
    data: Vec<Vec<Option<f64>>>,
}

pub(super) struct Pivot {
    pub(super) matrix: Option<Matrix>,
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
    axes: &[usize],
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
        if axes.contains(&index) || Some(index) == filter {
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

fn axis(spec: &Dict, key: &str, labels: &[String]) -> Result<Vec<usize>> {
    let names = match spec.get(key) {
        Ok(name @ Value::Str(_)) => std::slice::from_ref(name),
        Ok(Value::Array(names)) if (1..=4).contains(&names.len()) => names.as_slice(),
        Err(_) if key == "columns" => return Ok(vec![]),
        _ => return Err(format!("expected one to four pivot fields for `{key}`")),
    };
    names
        .iter()
        .map(|name| match name {
            Value::Str(s) => lookup(labels, s.as_str()),
            _ => Err(format!("expected a text field title for pivot `{key}`")),
        })
        .collect()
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
    if sheet.len() != 2
        || spec.len()
            != 4 + usize::from(spec.contains("filter"))
                + usize::from(spec.contains("columns"))
    {
        return Err("unexpected property on dedicated pivot sheet".into());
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
    let row_fields = axis(spec, "rows", &labels)?;
    let col_fields = axis(spec, "columns", &labels)?;
    let axes = [row_fields.as_slice(), col_fields.as_slice()].concat();
    let matrix_layout = axes.len() > 1;
    let group_col = row_fields[0];
    let rows = labels[group_col].clone();
    let filter = spec
        .contains("filter")
        .then(|| lookup(&labels, field(spec, "filter")?))
        .transpose()?;
    for (i, &col) in axes.iter().enumerate() {
        if axes[..i].contains(&col) || filter == Some(col) {
            return Err("pivot rows, columns and filter must use distinct fields".into());
        }
    }
    let measures = measure_list(spec, &labels, &mut seen, &axes, filter)?;
    if !col_fields.is_empty() && measures.len() != 1 {
        return Err("multiple pivot axes require a single measure".into());
    }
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
        if matrix_layout {
            records.push(fields);
            continue;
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
    let matrix = matrix_layout
        .then(|| Matrix::build(row_fields, col_fields, &labels, &records, &measures))
        .transpose()?;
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
    let totals = if matrix_layout { vec![] } else { finish(grand)? };
    Ok(Pivot {
        matrix,
        source: source.into(),
        rows,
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
        let cells = if let Some(matrix) = &self.matrix {
            (matrix.row_fields.len() + matrix.width())
                * (matrix.row_keys.len() + matrix.header_rows + 1)
        } else {
            (self.measures.len() + 1) * (self.groups.len() + 2) + usize::from(multi)
        } + 2 * usize::from(self.filter.is_some());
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
        if let Some(matrix) = &self.matrix {
            return matrix.write(self, ws, header, &highlight);
        }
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

impl Matrix {
    // The grid always includes at least the grand total row.
    pub(super) fn width(&self) -> usize {
        self.data[0].len()
    }

    fn build(
        row_fields: Vec<usize>,
        col_fields: Vec<usize>,
        labels: &[String],
        records: &[Vec<Value>],
        measures: &[Measure],
    ) -> Result<Self> {
        // Match the cache writer's first-seen item IDs. Each field has a
        // separate dictionary, independent of the other fields on its axis.
        let mut items = vec![Vec::<usize>::new(); labels.len()];
        let mut indices = vec![HashMap::<String, usize>::new(); labels.len()];
        let mut keys = Vec::with_capacity(records.len());
        let mut ids = vec![0; labels.len()];
        for (i, fields) in records.iter().enumerate() {
            for (col, value) in fields.iter().enumerate() {
                let axis = row_fields.contains(&col) || col_fields.contains(&col);
                let Value::Str(text) = value else {
                    if axis {
                        return Err(format!(
                            "pivot axis `{}` must contain text",
                            labels[col]
                        ));
                    }
                    continue;
                };
                let name =
                    if axis { text.as_str().to_lowercase() } else { text.to_string() };
                let id = *indices[col].entry(name).or_insert_with(|| {
                    items[col].push(i);
                    items[col].len() - 1
                });
                if axis && records[items[col][id]][col] != *value {
                    return Err(format!(
                        "ambiguous pivot labels differing only by case: `{text}`"
                    ));
                }
                ids[col] = id;
            }
            let key =
                |axis: &[usize]| axis.iter().map(|&col| ids[col]).collect::<Vec<_>>();
            keys.push((key(&row_fields), key(&col_fields)));
        }
        drop(indices);
        let mut row_keys: Vec<_> = keys.iter().map(|(row, _)| row.clone()).collect();
        row_keys.sort_unstable();
        row_keys.dedup();
        let mut col_keys = vec![];
        if !col_fields.is_empty() {
            col_keys.extend(keys.iter().map(|(_, col)| col.clone()));
            col_keys.sort_unstable();
            col_keys.dedup();
        }
        // Keep room for the row labels and grand totals, including empty
        // intersections: a small sparse input can imply a very large grid.
        // A column axis has a single measure and one total column. Without
        // that axis each measure has its own column.
        let width = col_keys.len() + measures.len();
        let height = row_keys.len() + 1;
        // Multiple measures introduce Excel's synthetic Values field.
        let header_rows = 1 + col_fields.len() + usize::from(measures.len() > 1);
        if width < col_fields.len() {
            return Err(
                "pivot has too few data columns to display its field headers".into()
            );
        }
        if row_keys.len() > MAX_GROUPS
            || row_fields.len() + width > COLS
            || row_fields.len() + width > MAX_CACHE_CELLS / (height + header_rows)
        {
            return Err(
                "expanded pivot matrix exceeds the worksheet or cell limit".into()
            );
        }

        // Every observation contributes directly to each total. This keeps
        // averages weighted and distinguishes a missing combination from zero.
        let mut grid = vec![vec![Summary::default(); width]; height];
        for ((row, col), fields) in keys.into_iter().zip(records) {
            let r = row_keys.binary_search(&row).unwrap();
            let bottom = height - 1;
            for (j, measure) in measures.iter().enumerate() {
                let Value::Float(value) = fields[measure.index] else {
                    return Err(format!(
                        "pivot values column `{}` must be numeric",
                        labels[measure.index]
                    ));
                };
                if !col_keys.is_empty() {
                    let c = col_keys.binary_search(&col).unwrap();
                    grid[r][c].add(value, &measure.aggregate);
                    grid[bottom][c].add(value, &measure.aggregate);
                }
                let column = col_keys.len() + j;
                grid[r][column].add(value, &measure.aggregate);
                grid[bottom][column].add(value, &measure.aggregate);
            }
        }
        let data = grid
            .into_iter()
            .map(|row| {
                row.into_iter()
                    .enumerate()
                    .map(|(j, summary)| {
                        let measure =
                            if col_keys.is_empty() { &measures[j] } else { &measures[0] };
                        (summary.count != 0)
                            .then(|| summary.finish(&measure.aggregate))
                            .transpose()
                    })
                    .collect::<Result<Vec<_>>>()
            })
            .collect::<Result<_>>()?;
        Ok(Self {
            row_fields,
            col_fields,
            row_keys,
            col_keys,
            header_rows,
            counts: items.iter().map(Vec::len).collect(),
            items,
            data,
        })
    }

    fn write(
        &self,
        pivot: &Pivot,
        ws: &mut Worksheet,
        top: u32,
        highlight: &Format,
    ) -> Result<()> {
        let header = top + self.header_rows as u32 - 1;
        let left = self.row_fields.len() as u16;
        let right = left + self.width() as u16 - 1;
        let bottom = header + 1 + self.row_keys.len() as u32;
        ws.set_column_range_width(0, left - 1, 26.).map_err(error)?;
        ws.set_column_range_width(left, right, 24.).map_err(error)?;
        if self.col_fields.is_empty() {
            if pivot.measures.len() > 1 {
                ws.write_string_with_format(top, left, "Values", highlight)
                    .map_err(error)?;
            }
            for (i, measure) in pivot.measures.iter().enumerate() {
                ws.write_string_with_format(
                    header,
                    left + i as u16,
                    &measure.caption,
                    highlight,
                )
                .map_err(error)?;
            }
        } else {
            ws.write_string_with_format(top, 0, &pivot.measures[0].caption, highlight)
                .map_err(error)?;
            for (i, &field) in self.col_fields.iter().enumerate() {
                ws.write_string_with_format(
                    top,
                    left + i as u16,
                    &pivot.labels[field],
                    highlight,
                )
                .map_err(error)?;
            }
            ws.write_string_with_format(top + 1, right, "Grand Total", highlight)
                .map_err(error)?;
        }
        for (i, &field) in self.row_fields.iter().enumerate() {
            ws.write_string_with_format(
                header,
                i as u16,
                &pivot.labels[field],
                highlight,
            )
            .map_err(error)?;
        }
        ws.write_string_with_format(bottom, 0, "Grand Total", highlight)
            .map_err(error)?;

        // Excel's tabular layout leaves a parent label blank when the
        // matching prefix has already been displayed in the preceding item.
        for (fields, keys, vertical) in [
            (&self.row_fields, &self.row_keys, true),
            (&self.col_fields, &self.col_keys, false),
        ] {
            for (i, key) in keys.iter().enumerate() {
                for (depth, &field) in fields.iter().enumerate() {
                    if i > 0 && key[..=depth] == keys[i - 1][..=depth] {
                        continue;
                    }
                    let record = self.items[field][key[depth]];
                    let Value::Str(label) = &pivot.records[record][field] else {
                        unreachable!("validated text pivot field")
                    };
                    if vertical {
                        ws.write_string(
                            header + 1 + i as u32,
                            depth as u16,
                            label.as_str(),
                        )
                        .map_err(error)?;
                    } else {
                        ws.write_string_with_format(
                            top + 1 + depth as u32,
                            left + i as u16,
                            label.as_str(),
                            highlight,
                        )
                        .map_err(error)?;
                    }
                }
            }
        }
        for (i, entries) in self.data.iter().enumerate() {
            let row = header + 1 + i as u32;
            for (j, entry) in entries.iter().enumerate() {
                let Some(value) = entry else { continue };
                let col = left + j as u16;
                if row == bottom || (col == right && !self.col_fields.is_empty()) {
                    ws.write_number_with_format(row, col, *value, highlight)
                        .map_err(error)?;
                } else {
                    ws.write_number(row, col, *value).map_err(error)?;
                }
            }
        }
        Ok(())
    }
}
