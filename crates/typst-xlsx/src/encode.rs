//! Validate the workbook and serialize typed cells to `SpreadsheetML`.
mod pictures;
mod pivot;
mod pivot_xml;
mod print;
mod rules;
mod table;

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use rust_xlsxwriter::{
    Chart, ChartDataLabel, ChartFormat, ChartLegendPosition, ChartLine, ChartMarker,
    ChartMarkerType, ChartSolidFill, ChartType, Color, DocProperties, ExcelDateTime,
    Format, FormatAlign, FormatBorder, FormatUnderline, Formula, Note, ProtectionOptions,
    Url, Workbook, Worksheet, XlsxError, row_col_to_cell,
};
use typst_library::foundations::{Array, Datetime, Dict, Value};

type Result<T> = std::result::Result<T, String>;
const ROWS: usize = 1 << 20;
const COLS: usize = 1 << 14;

// The writer materializes every cell in a merged range. Limit expansion
// independently of the size of the Typst source (arrays can also be shared).
const MAX_CELLS: usize = 2_000_000;

fn error(err: XlsxError) -> String {
    err.to_string()
}

pub(crate) fn encode(sheets: &Array) -> Result<Vec<u8>> {
    if sheets.is_empty() {
        return Err("a workbook needs at least one sheet".into());
    }

    let mut book = Workbook::new();
    // Do not introduce wall-clock changes when recompiling the same input.
    let epoch = ExcelDateTime::from_ymd(1980, 1, 1).map_err(error)?;
    book.set_properties(&DocProperties::new().set_creation_datetime(&epoch));

    let mut budget = Budget::default();
    for (index, sheet) in sheets.iter().enumerate() {
        let Value::Dict(sheet) = sheet else {
            return Err(format!("expected a sheet at index {index}"));
        };
        let Ok(Value::Str(name)) = sheet.get("name") else {
            return Err(format!("sheet at index {index} must have a string name"));
        };
        let name = name.as_str();
        if name.trim().is_empty()
            || name.chars().any(char::is_control)
            || name.encode_utf16().count() > 31
            || name.eq_ignore_ascii_case("History")
        {
            return Err(format!("invalid worksheet name `{name}`"));
        }
        if !budget.names.insert(name.to_lowercase()) {
            return Err(format!("duplicate worksheet name `{name}`"));
        }
    }
    // Resolve references against the complete workbook, including later sheets.
    let mut pivots = vec![];
    let mut cache_cells = 0;
    for (index, sheet) in sheets.iter().enumerate() {
        let Value::Dict(sheet) = sheet else { unreachable!() };
        let Ok(Value::Str(name)) = sheet.get("name") else { unreachable!() };
        let name = name.as_str();
        let ws = book.add_worksheet();
        ws.set_name(name).map_err(error)?;
        if sheet.contains("pivot") {
            if pivots.len() >= 16 {
                return Err("workbook exceeds 16 pivot tables".into());
            }
            let pivot = pivot::prepare(sheets, sheet)
                .map_err(|err| format!("worksheet `{name}`: {err}"))?;
            cache_cells += pivot.records.len() * pivot.labels.len();
            if cache_cells > MAX_CELLS {
                return Err("workbook exceeds pivot cache cell budget".into());
            }
            pivot.write(ws, &mut budget)?;
            pivots.push((index + 1, pivot));
            continue;
        }
        write_sheet(ws, sheet, &mut budget)
            .map_err(|err| format!("worksheet `{name}`: {err}"))?;
    }
    let bytes = book.save_to_buffer().map_err(error)?;
    if pivots.is_empty() {
        return Ok(bytes);
    }
    pivot_xml::attach(bytes, &pivots)
        .map_err(|e| format!("failed to write pivot tables: {e}"))
}

#[derive(Default)]
struct Budget {
    names: HashSet<String>,
    table_names: HashSet<String>,
    rules: usize,
    cells: usize,
    formats: HashSet<Format>,
    hyperlinks: usize,
    // Only the current sheet's defaults. Blank cells also consume the cell budget.
    defaults: HashMap<(usize, usize), Dict>,
    dimensions: usize,
    pictures: pictures::Budget,
    charts: usize,
    points: usize,
    // Current sheet's scatter coordinates awaiting numeric cell values.
    scatter: HashSet<(usize, usize)>,
}

// A shared array may be applied to many sheets, even when no cells are written.
fn reserve_dimensions(budget: &mut Budget, count: usize) -> Result<()> {
    if count > MAX_CELLS - budget.dimensions {
        return Err(format!("workbook exceeds {MAX_CELLS} row and column settings"));
    }
    budget.dimensions += count;
    Ok(())
}

fn write_sheet(ws: &mut Worksheet, sheet: &Dict, budget: &mut Budget) -> Result<()> {
    budget.defaults.clear();
    budget.hyperlinks = 0;
    let mut freeze_rows = 0;
    let mut freeze_cols = 0;
    let mut filter = false;
    let mut protect = false;
    let mut protection = ProtectionOptions::default();
    let mut rows = None;
    let mut positioned = None;
    let mut table = None;
    let mut tables = None;
    let mut images = None;
    let mut charts = None;
    let mut dimensions = Dimensions::default();
    for (key, value) in sheet {
        match (key.as_str(), value) {
            ("name", _) => {}
            ("styles", Value::Array(array)) => rules::styles(ws, array, budget)?,
            ("print", Value::Dict(spec)) => print::apply(ws, spec)?,
            ("validations", Value::Array(array)) => {
                rules::validations(ws, array, &mut budget.rules)?;
            }
            ("conditions", Value::Array(array)) => {
                rules::conditions(ws, array, &mut budget.rules)?;
            }
            ("table", Value::Dict(spec)) => table = Some(spec),
            ("tables", Value::Array(specs)) => {
                tables = (!specs.is_empty()).then_some(specs);
            }
            ("rows", Value::Array(array)) => rows = Some(array),
            ("cells", Value::Array(array)) => {
                positioned = (!array.is_empty()).then_some(array);
            }
            ("freeze-rows", Value::Int(n)) if (0..ROWS as i64).contains(n) => {
                freeze_rows = *n as u32;
            }
            ("freeze-columns", Value::Int(n)) if (0..COLS as i64).contains(n) => {
                freeze_cols = *n as u16;
            }
            ("auto-filter", Value::Bool(enabled)) => filter = *enabled,
            ("protect", Value::Bool(enabled)) => protect = *enabled,
            ("allow-sort", Value::Bool(enabled)) => protection.sort = *enabled,
            ("allow-filter", Value::Bool(enabled)) => {
                protection.use_autofilter = *enabled;
            }
            ("images", Value::Array(array)) => images = Some(array),
            ("charts", Value::Array(array)) => charts = Some(array),
            ("heights", Value::Array(array)) if array.len() <= ROWS => {
                reserve_dimensions(budget, array.len())?;
                for (row, height) in array.iter().enumerate() {
                    let height = number(height)
                        .map_err(|e| format!("invalid height at row {}: {e}", row + 1))?;
                    // The writer rounds to whole pixels and zero pixels hides a row.
                    if !(0.75..=409.).contains(&height) {
                        return Err(format!(
                            "invalid height {height} at row {}",
                            row + 1
                        ));
                    }
                    ws.set_row_height(row as u32, height).map_err(error)?;
                    dimensions.heights.push((height * 4.0 / 3.0).round() as usize);
                }
            }
            ("hidden-rows" | "hidden-columns", Value::Array(array)) => {
                let rows = key.as_str() == "hidden-rows";
                let limit = if rows { ROWS } else { COLS };
                if array.len() > limit {
                    return Err(format!("too many entries in `{key}`"));
                }
                reserve_dimensions(budget, array.len())?;
                let mut seen = HashSet::new();
                for index in array {
                    let Value::Int(n) = index else {
                        return Err(format!("expected integer indices in `{key}`"));
                    };
                    if !(1..=limit as i64).contains(n) {
                        return Err(format!(
                            "index {n} in `{key}` must be between 1 and {limit}"
                        ));
                    }
                    if !seen.insert(*n) {
                        return Err(format!("duplicate index {n} in `{key}`"));
                    }
                    if rows {
                        dimensions.hidden_rows.insert((*n - 1) as usize);
                        ws.set_row_hidden((*n - 1) as u32).map_err(error)?;
                    } else {
                        dimensions.hidden_cols.insert((*n - 1) as usize);
                        ws.set_column_hidden((*n - 1) as u16).map_err(error)?;
                    }
                }
            }
            ("widths", Value::Array(array)) if array.len() <= COLS => {
                reserve_dimensions(budget, array.len())?;
                for (col, width) in array.iter().enumerate() {
                    let width = number(width)?;
                    if !(0.05..=255.).contains(&width) {
                        return Err(format!(
                            "invalid column width {width} at index {col}"
                        ));
                    }
                    ws.set_column_width(col as u16, width).map_err(error)?;
                    // Match the default Excel font's character-to-pixel conversion.
                    dimensions.widths.push(if width < 1. {
                        (width * 12.).round() as usize
                    } else {
                        (width * 7.).round() as usize + 5
                    });
                }
            }
            _ => return Err(format!("unknown or invalid sheet property `{key}`")),
        }
    }
    if protect {
        ws.protect_with_options(&protection);
    } else if protection.sort || protection.use_autofilter {
        return Err("allow-sort and allow-filter require protect: true".into());
    }
    ws.set_freeze_panes(freeze_rows, freeze_cols).map_err(error)?;
    // Without a caller-provided cached value, leave it empty until Excel
    // recalculates. A synthetic zero would misrepresent the formula.
    ws.set_formula_result_default("");
    let rows = rows.ok_or("missing rows")?;
    if rows.len() > ROWS {
        return Err(format!("more than {ROWS} rows"));
    }

    let mut sources = HashSet::new();
    if let Some(charts) = charts {
        insert_charts(ws, charts, &dimensions, budget, &mut sources)?;
    }

    if let Some(images) = images {
        pictures::insert(ws, images, &dimensions, &mut budget.pictures)?;
    }

    if table.is_some() && tables.is_some() {
        return Err("cannot combine table and tables".into());
    }
    if table.is_some() && (!rows.is_empty() || filter) {
        return Err("cannot combine a table with rows or auto-filter: true".into());
    }
    if tables.is_some() && filter {
        return Err("cannot combine tables with auto-filter: true".into());
    }

    // Positional cells arrive in row order, so each column's occupied
    // intervals are sorted and disjoint, including vertical merges.
    let mut occupied: Vec<Vec<Range<usize>>> =
        if positioned.is_some() || (tables.is_some() && !rows.is_empty()) {
            vec![vec![]; COLS]
        } else {
            vec![]
        };

    // For each column track the first row available after a spanning cell.
    let mut free = vec![0_usize; COLS];
    let mut width = 0;
    for (row, cells) in rows.iter().enumerate() {
        let Value::Array(cells) = cells else {
            return Err(format!("expected an array in row {}", row + 1));
        };
        let mut col = 0;
        for cell in cells {
            while col < COLS && free[col] > row {
                col += 1;
            }
            if col == COLS {
                return Err(format!("row {} exceeds {COLS} columns", row + 1));
            }
            let remaining = &mut free[col..];
            let span = write_cell(ws, row, col, cell, remaining, budget, filter)
                .map_err(|err| {
                    format!("{}: {err}", row_col_to_cell(row as u32, col as u16))
                })?;
            // A chart may refer to a declared cell, including an explicit
            // blank, but not to padding inserted by a merge or a ragged row.
            if !sources.is_empty() {
                sources.remove(&(row, col));
            }
            if !occupied.is_empty() {
                for column in &mut occupied[col..col + span] {
                    if let Some(last) = column.last_mut()
                        && last.end == row
                    {
                        last.end = free[col];
                    } else {
                        column.push(row..free[col]);
                    }
                }
            }
            col += span;
        }
        if row == 0 && filter && col == 0 {
            return Err("auto-filter needs a header row".into());
        }
        width = width.max(col);
    }
    if let Some(cells) = positioned {
        // Absolute cells may be specified in any order. Reuse the scratch
        // slice for each span, then check the combined intervals by column.
        free.fill(0);
        for (index, spec) in cells.iter().enumerate() {
            let (row, col, cell) = positioned_cell(spec)
                .map_err(|err| format!("cell at index {index}: {err}"))?;
            let span = write_cell(
                ws,
                row,
                col,
                cell,
                &mut free[col..],
                budget,
                filter && col < width,
            )
            .map_err(|err| {
                format!("{}: {err}", row_col_to_cell(row as u32, col as u16))
            })?;
            for column in &mut occupied[col..col + span] {
                column.push(row..free[col]);
            }
            free[col..col + span].fill(0);
            sources.remove(&(row, col));
        }
        for (col, ranges) in occupied.iter_mut().enumerate() {
            ranges.sort_unstable_by_key(|range| range.start);
            for pair in ranges.windows(2) {
                if pair[0].end > pair[1].start {
                    let address = row_col_to_cell(pair[1].start as u32, col as u16);
                    return Err(format!("overlapping cells at {address}"));
                }
            }
        }
    }
    if let Some(spec) = table {
        table::write(ws, spec, budget, &mut sources, &occupied)?;
    }
    if let Some(specs) = tables {
        for (index, spec) in specs.iter().enumerate() {
            let Value::Dict(spec) = spec else {
                return Err(format!("expected a table at index {index}"));
            };
            table::write(ws, spec, budget, &mut sources, &occupied)
                .map_err(|err| format!("table at index {index}: {err}"))?;
        }
    }
    if let Some(&(row, col)) = sources.iter().min() {
        return Err(format!(
            "chart range references missing cell {}",
            row_col_to_cell(row as u32, col as u16)
        ));
    }
    if let Some(&(row, col)) = budget.scatter.iter().min() {
        return Err(format!(
            "scatter chart requires a numeric cell or numeric formula result at {}",
            row_col_to_cell(row as u32, col as u16)
        ));
    }
    if filter {
        if width == 0 {
            return Err("auto-filter needs a header row".into());
        }
        ws.autofilter(0, 0, (rows.len() - 1) as u32, (width - 1) as u16)
            .map_err(error)?;
    }
    Ok(())
}

fn positioned_cell(spec: &Value) -> Result<(usize, usize, &Value)> {
    let Value::Dict(props) = spec else {
        return Err("expected an excel.at dictionary".into());
    };
    let (Ok(Value::Str(at)), Ok(cell), 2) =
        (props.get("at"), props.get("cell"), props.len())
    else {
        return Err("expected an excel.at dictionary with at and cell".into());
    };
    let (row, col) =
        address(at.as_str()).map_err(|_| format!("invalid cell reference `{at}`"))?;
    Ok((row, col, cell))
}

/// Parse a local A1 reference without allowing sheet names or formulas.
fn address(s: &str) -> Result<(usize, usize)> {
    let invalid = || format!("invalid chart cell reference `{s}`");
    let cell = s.strip_prefix('$').unwrap_or(s);
    let n = cell.bytes().take_while(u8::is_ascii_alphabetic).count();
    let (letters, digits) = cell.split_at(n);
    let digits = digits.strip_prefix('$').unwrap_or(digits);
    if !(1..=3).contains(&n)
        || digits.starts_with('0')
        || !digits.bytes().all(|b| b.is_ascii_digit())
    {
        return Err(invalid());
    }
    let row = digits.parse::<usize>().map_err(|_| invalid())?;
    let col = letters.bytes().fold(0_usize, |acc, b| {
        acc * 26 + usize::from(b.to_ascii_uppercase() - b'A' + 1)
    });
    if row > ROWS || col > COLS {
        return Err(invalid());
    }
    Ok((row - 1, col - 1))
}

struct SeriesRange {
    first: usize,
    last: usize,
    col: usize,
}

impl SeriesRange {
    fn parse(range: &str) -> Result<Self> {
        let (start, end) = range.split_once(':').unwrap_or((range, range));
        let (first, col) = address(start)?;
        let (last, other) = address(end)?;
        if col != other || first > last {
            return Err(format!(
                "expected an ascending single-column chart range, found `{range}`"
            ));
        }
        Ok(Self { first, last, col })
    }

    fn tuple<'a>(&self, name: &'a str) -> (&'a str, u32, u16, u32, u16) {
        (name, self.first as u32, self.col as u16, self.last as u32, self.col as u16)
    }
}

/// The writer can interpret labels as live range references. Accept only
/// literal text for both chart titles and series names.
fn chart_label(label: &str, field: &str) -> Result<()> {
    if label.trim().is_empty()
        || label.trim_start().starts_with('=')
        || label.contains('!')
        || label.chars().any(char::is_control)
        || label.encode_utf16().count() > 255
    {
        return Err(format!("expected a literal {field} of at most 255 characters"));
    }
    check_text(label)
}

struct Series<'a> {
    label: Option<&'a str>,
    values: SeriesRange,
    plot: Plot,
    color: Option<Color>,
    data_labels: bool,
}

enum Plot {
    Base,
    Line { secondary: bool },
}

fn chart_series(values: &Value, column_chart: bool) -> Result<Vec<Series<'_>>> {
    let entries = match values {
        Value::Str(range) => {
            return Ok(vec![Series {
                label: None,
                values: SeriesRange::parse(range.as_str())?,
                plot: Plot::Base,
                color: None,
                data_labels: false,
            }]);
        }
        Value::Array(entries) if (1..=255).contains(&entries.len()) => entries,
        _ => return Err("expected a chart range or 1 to 255 named series".into()),
    };
    let mut series = Vec::with_capacity(entries.len());
    let mut names = HashSet::new();
    for (index, entry) in entries.iter().enumerate() {
        let invalid = || format!("expected excel.series at index {index}");
        let Value::Dict(dict) = entry else { return Err(invalid()) };
        let (Ok(Value::Str(name)), Ok(Value::Str(range))) =
            (dict.get("name"), dict.get("values"))
        else {
            return Err(invalid());
        };
        let mut kind = None;
        let mut secondary = false;
        let mut series_color = None;
        let mut data_labels = false;
        for (key, value) in dict {
            match (key.as_str(), value) {
                ("name" | "values", _) => {}
                ("kind", Value::Str(s)) => kind = Some(s.as_str()),
                ("secondary", Value::Bool(b)) => secondary = *b,
                ("color", v) => series_color = Some(color(v)?),
                ("data-labels", Value::Bool(b)) => data_labels = *b,
                _ => {
                    return Err(format!(
                        "unknown or invalid property `{key}` in chart series at index {index}"
                    ));
                }
            }
        }
        let plot = match kind {
            Some("line") if column_chart => Plot::Line { secondary },
            Some(_) if !column_chart => {
                return Err("only column charts support a series kind override".into());
            }
            None | Some("column") if !secondary => Plot::Base,
            None | Some("column") => {
                return Err(
                    "secondary axis requires a line series in a column chart".into()
                );
            }
            Some(other) => {
                return Err(format!("unsupported chart series kind `{other}`"));
            }
        };
        let name = name.as_str();
        chart_label(name, "chart series name")?;
        if !names.insert(name.trim().to_lowercase()) {
            return Err(format!("duplicate chart series name `{name}`"));
        }
        series.push(Series {
            label: Some(name),
            values: SeriesRange::parse(range.as_str())?,
            plot,
            color: series_color,
            data_labels,
        });
    }
    if !series.iter().any(|s| matches!(s.plot, Plot::Base)) {
        return Err("a column chart requires at least one column series".into());
    }
    Ok(series)
}

/// Match the writer's drawing placement after applying custom and hidden dimensions.
#[derive(Default)]
struct Dimensions {
    widths: Vec<usize>,
    heights: Vec<usize>,
    hidden_cols: HashSet<usize>,
    hidden_rows: HashSet<usize>,
}

impl Dimensions {
    fn fits(&self, row: usize, col: usize, width: usize, height: usize) -> bool {
        let fits_axis = |range: std::ops::Range<usize>,
                         sizes: &[usize],
                         hidden: &HashSet<usize>,
                         default: usize,
                         pixels: usize| {
            let mut available = 0;
            for i in range {
                if !hidden.contains(&i) {
                    available += sizes.get(i).copied().unwrap_or(default);
                    if available > pixels {
                        return true;
                    }
                }
            }
            false
        };
        fits_axis(col..COLS, &self.widths, &self.hidden_cols, 64, width)
            && fits_axis(row..ROWS, &self.heights, &self.hidden_rows, 20, height)
    }
}

fn configure_chart(
    chart: &mut Chart,
    kind: ChartType,
    spec: &Dict,
    series: &[Series<'_>],
) -> Result<()> {
    for (key, value) in spec {
        let key = key.as_str();
        if matches!(key, "kind" | "categories" | "values" | "at" | "title") {
            continue;
        }
        let Value::Str(text) = value else {
            return Err(format!("expected a string for chart property `{key}`"));
        };
        let text = text.as_str();
        match key {
            "legend" => {
                let position = match text {
                    "left" => ChartLegendPosition::Left,
                    "right" => ChartLegendPosition::Right,
                    "top" => ChartLegendPosition::Top,
                    "bottom" => ChartLegendPosition::Bottom,
                    "none" => {
                        chart.legend().set_hidden();
                        continue;
                    }
                    _ => return Err(format!("invalid chart legend position `{text}`")),
                };
                chart.legend().set_position(position);
            }
            "x-title" | "y-title" | "y2-title" => {
                chart_label(text, "chart axis title")?;
                if matches!(kind, ChartType::Pie | ChartType::Doughnut | ChartType::Radar)
                {
                    return Err(
                        "pie, doughnut and radar charts do not support axis titles"
                            .into(),
                    );
                }
                let axis = match key {
                    "x-title" => chart.x_axis(),
                    "y-title" => chart.y_axis(),
                    _ if series
                        .iter()
                        .any(|s| matches!(s.plot, Plot::Line { secondary: true })) =>
                    {
                        chart.y2_axis()
                    }
                    _ => return Err("y2-title requires a secondary line series".into()),
                };
                axis.set_name(text);
            }
            _ => return Err(format!("unknown chart property `{key}`")),
        }
    }
    Ok(())
}

fn insert_charts(
    ws: &mut Worksheet,
    charts: &Array,
    dimensions: &Dimensions,
    budget: &mut Budget,
    sources: &mut HashSet<(usize, usize)>,
) -> Result<()> {
    if charts.len() > 128 - budget.charts {
        return Err("workbook exceeds 128 charts".into());
    }
    budget.charts += charts.len();
    let mut anchors = HashSet::new();
    let name = ws.name();
    for spec in charts {
        let Value::Dict(spec) = spec else {
            return Err("expected an excel.chart dictionary".into());
        };
        let field = |key: &str| match spec.get(key) {
            Ok(Value::Str(s)) => Ok(s.as_str()),
            _ => Err(format!("missing or invalid chart property `{key}`")),
        };
        let kind = match field("kind")? {
            "column" => ChartType::Column,
            "stacked-column" => ChartType::ColumnStacked,
            "bar" => ChartType::Bar,
            "stacked-bar" => ChartType::BarStacked,
            "line" => ChartType::Line,
            "area" => ChartType::Area,
            "pie" => ChartType::Pie,
            "doughnut" => ChartType::Doughnut,
            "radar" => ChartType::Radar,
            "scatter" => ChartType::Scatter,
            other => return Err(format!("unsupported chart type `{other}`")),
        };
        let categories = SeriesRange::parse(field("categories")?)?;
        let series = chart_series(
            spec.get("values").map_err(|_| "missing chart values")?,
            matches!(kind, ChartType::Column),
        )?;
        if matches!(kind, ChartType::Pie) && series.len() != 1 {
            return Err("a pie chart requires exactly one series".into());
        }
        let at = field("at")?;
        let title = field("title")?;
        let (row, col) = address(at)?;
        if !anchors.insert((row, col)) {
            return Err(format!("duplicate chart anchor `{at}`"));
        }
        // Native charts occupy 480 by 288 pixels. Both drawing anchors must
        // fit inside the grid, even when the source data is far to the left.
        if !dimensions.fits(row, col, 480, 288) {
            return Err(format!("chart at `{at}` would extend outside the worksheet"));
        }
        let count = categories.last - categories.first + 1;
        if count > (1_000_000 - budget.points) / series.len() {
            return Err("workbook exceeds 1000000 chart points".into());
        }
        budget.points += count * series.len();
        // Unlike label-based charts, scatter charts need two numeric axes.
        // Only the typed cell writer can resolve these coordinates, so table
        // headers or implicit cells cannot accidentally pass as numeric data.
        let sources = if matches!(kind, ChartType::Scatter) {
            &mut budget.scatter
        } else {
            &mut *sources
        };
        sources.extend((categories.first..=categories.last).map(|r| (r, categories.col)));
        let mut chart = Chart::new(kind);
        configure_chart(&mut chart, kind, spec, &series)?;
        if !title.is_empty() {
            chart_label(title, "chart title")?;
            chart.title().set_name(title);
        }
        // A combined chart has a single line layer shared by all its line
        // series. Axis selection is independent for each line.
        let mut lines = None;
        for Series { label, values, plot, color, data_labels } in series {
            if count != values.last - values.first + 1 {
                return Err("chart categories and values must have equal length".into());
            }
            sources.extend((values.first..=values.last).map(|r| (r, values.col)));
            let data = match plot {
                Plot::Base => chart.add_series(),
                Plot::Line { secondary } => lines
                    .get_or_insert_with(|| Chart::new(ChartType::Line))
                    .add_series()
                    .set_secondary_axis(secondary),
            };
            data.set_categories(categories.tuple(&name))
                .set_values(values.tuple(&name));
            if let Some(label) = label {
                data.set_name(label);
            }
            if data_labels {
                data.set_data_label(ChartDataLabel::new().show_value());
            }
            if let Some(color) = color {
                if matches!(plot, Plot::Line { .. })
                    || matches!(kind, ChartType::Line | ChartType::Radar)
                {
                    data.set_format(ChartLine::new().set_color(color));
                } else if matches!(kind, ChartType::Scatter) {
                    // Scatter plots have markers but no connecting line.
                    data.set_marker(
                        ChartMarker::new().set_type(ChartMarkerType::Circle).set_format(
                            ChartFormat::new()
                                .set_solid_fill(ChartSolidFill::new().set_color(color))
                                .set_line(ChartLine::new().set_color(color)),
                        ),
                    );
                } else {
                    data.set_format(ChartSolidFill::new().set_color(color));
                }
            }
        }
        if let Some(lines) = lines {
            chart.combine(&lines);
        }
        ws.insert_chart(row as u32, col as u16, &chart).map_err(error)?;
    }
    Ok(())
}

fn border_style(value: &Value) -> Result<FormatBorder> {
    let Value::Str(style) = value else {
        return Err("expected a border style string".into());
    };
    Ok(match style.as_str() {
        "none" => FormatBorder::None,
        "thin" => FormatBorder::Thin,
        "medium" => FormatBorder::Medium,
        "thick" => FormatBorder::Thick,
        "double" => FormatBorder::Double,
        "dashed" => FormatBorder::Dashed,
        "dotted" => FormatBorder::Dotted,
        "hair" => FormatBorder::Hair,
        "medium-dashed" => FormatBorder::MediumDashed,
        "dash-dot" => FormatBorder::DashDot,
        "medium-dash-dot" => FormatBorder::MediumDashDot,
        "dash-dot-dot" => FormatBorder::DashDotDot,
        "medium-dash-dot-dot" => FormatBorder::MediumDashDotDot,
        "slant-dash-dot" => FormatBorder::SlantDashDot,
        _ => return Err(format!("unknown border style `{style}`")),
    })
}

fn borders(mut format: Format, value: &Value) -> Result<Format> {
    let Value::Dict(sides) = value else {
        return Ok(format.set_border(border_style(value)?));
    };
    if sides.is_empty() {
        return Err("expected at least one border side".into());
    }
    for (side, value) in sides {
        let style = border_style(value)?;
        format = match side.as_str() {
            "top" => format.set_border_top(style),
            "right" => format.set_border_right(style),
            "bottom" => format.set_border_bottom(style),
            "left" => format.set_border_left(style),
            _ => return Err(format!("unknown border side `{side}`")),
        };
    }
    Ok(format)
}

fn register_format(budget: &mut Budget, format: &Format) -> Result<()> {
    if !budget.formats.contains(format) {
        budget.formats.insert(format.clone());
        if budget.formats.len() > 64_000 {
            return Err("workbook exceeds 64000 cell formats".into());
        }
    }

    Ok(())
}

fn cell_format(props: &Dict) -> Result<(Format, usize, usize)> {
    let (mut colspan, mut rowspan) = (1, 1);
    let mut format = Format::new();
    for (key, value) in props {
        match (key.as_str(), value) {
            ("value" | "formula" | "result", _) => {}
            // Range styles have neither a value nor a formula.
            ("link" | "note", Value::Str(_))
                if props.contains("value") || props.contains("formula") => {}
            ("colspan", Value::Int(n)) if (1..=COLS as i64).contains(n) => {
                colspan = *n as usize;
            }
            ("rowspan", Value::Int(n)) if (1..=ROWS as i64).contains(n) => {
                rowspan = *n as usize;
            }
            ("bold", Value::Bool(true)) => format = format.set_bold(),
            ("italic", Value::Bool(true)) => format = format.set_italic(),
            ("underline", Value::Bool(true)) => {
                format = format.set_underline(FormatUnderline::Single);
            }
            ("wrap", Value::Bool(true)) => format = format.set_text_wrap(),
            ("locked", Value::Bool(false)) => format = format.set_unlocked(),
            ("locked", Value::Bool(true)) => format = format.set_locked(),
            ("hidden-formula", Value::Bool(true)) => format = format.set_hidden(),
            ("hidden-formula", Value::Bool(false)) => format = format.unset_hidden(),
            ("bold" | "italic" | "underline" | "wrap", Value::Bool(false)) => {}
            ("font-name", Value::Str(name)) => {
                if name.as_str().trim().is_empty()
                    || name.encode_utf16().count() > 31
                    || name.chars().any(char::is_control)
                {
                    return Err(
                        "expected a nonempty font-name of at most 31 UTF-16 code units"
                            .into(),
                    );
                }
                check_text(name.as_str())?;
                format = format.set_font_name(name.as_str());
            }
            ("font-size", value) => {
                let size =
                    number(value).map_err(|e| format!("invalid font-size: {e}"))?;
                if !(1.0..=409.0).contains(&size) {
                    return Err("font-size must be between 1 and 409 points".into());
                }
                format = format.set_font_size(size);
            }
            ("border", value) => format = borders(format, value)?,
            ("border-color", v) => {
                if !props.contains("border") {
                    return Err("border-color requires a border".into());
                }
                format = format.set_border_color(color(v)?);
            }
            ("font-color", v) => format = format.set_font_color(color(v)?),
            ("fill-color", v) => format = format.set_background_color(color(v)?),
            ("number-format", Value::Str(s))
                if !s.is_empty() && s.encode_utf16().count() <= 255 =>
            {
                format = format.set_num_format(s.as_str());
            }
            ("valign", Value::Str(align)) => {
                format = format.set_align(match align.as_str() {
                    "top" => FormatAlign::Top,
                    "center" => FormatAlign::VerticalCenter,
                    "bottom" => FormatAlign::Bottom,
                    _ => return Err("valign must be top, center or bottom".into()),
                });
            }
            ("align", Value::Str(align)) => {
                format = format.set_align(match align.as_str() {
                    "left" => FormatAlign::Left,
                    "center" => FormatAlign::Center,
                    "right" => FormatAlign::Right,
                    _ => return Err("align must be left, center or right".into()),
                });
            }
            _ => return Err(format!("unknown or invalid cell property `{key}`")),
        }
    }
    Ok((format, colspan, rowspan))
}

fn write_cell(
    ws: &mut Worksheet,
    row: usize,
    col: usize,
    cell: &Value,
    // Available rows for this column and those to its right.
    free: &mut [usize],
    budget: &mut Budget,
    filter: bool,
) -> Result<usize> {
    let Value::Dict(props) = cell else {
        return Err("expected a cell dictionary".into());
    };
    let combined;
    let props = if let Some(defaults) = budget.defaults.get(&(row, col)) {
        combined = defaults.clone() + props.clone();
        &combined
    } else {
        props
    };
    let (mut format, colspan, rowspan) = cell_format(props)?;
    let right = col + colspan;
    let bottom = row + rowspan;
    if right > COLS || bottom > ROWS || colspan > free.len() {
        return Err("cell span exceeds worksheet bounds".into());
    }
    if free[..colspan].iter().any(|&next| next > row) {
        return Err("cell span overlaps a prior merged range".into());
    }
    free[..colspan].fill(bottom);
    if colspan > (MAX_CELLS - budget.cells) / rowspan {
        return Err(format!("workbook exceeds {MAX_CELLS} expanded cells"));
    }
    budget.cells += colspan * rowspan;

    let value = props.get("value").ok();
    let formula = props.get("formula").ok();
    let result = props.get("result").ok();
    if !budget.scatter.is_empty()
        && matches!(
            value.or(result),
            Some(
                Value::Int(_) | Value::Float(_) | Value::Decimal(_) | Value::Datetime(_)
            )
        )
    {
        budget.scatter.remove(&(row, col));
    }
    let mut date = None;
    if let Some(Value::Datetime(dt)) = value {
        let (serial, default) = datetime(dt)?;
        if !props.contains("number-format") {
            format = format.set_num_format(default);
        }
        date = Some(serial);
    }
    register_format(budget, &format)?;

    let (r, c) = (row as u32, col as u16);
    if colspan > 1 || rowspan > 1 {
        if filter && row == 0 {
            return Err("cannot merge cells in the auto-filter header".into());
        }
        ws.merge_range(r, c, (bottom - 1) as u32, (right - 1) as u16, "", &format)
            .map_err(error)?;
    }
    if let Ok(Value::Str(note)) = props.get("note") {
        let note = note.as_str();
        // The writer reserves 54 characters for the author prefix.
        if note.trim().is_empty()
            || note.encode_utf16().count() > 32713
            || note
                .chars()
                .any(|c| c.is_control() && !matches!(c, '\t' | '\n' | '\r'))
        {
            return Err("invalid note: expected nonempty text of at most 32713 UTF-16 code units without invalid control characters".into());
        }
        check_text(note)?;
        ws.insert_note(r, c, &Note::new(note).add_author_prefix(false))
            .map_err(error)?;
    }
    let link = props.get("link").ok();
    if link.is_some()
        && !matches!(value, Some(Value::Str(s)) if !s.as_str().trim().is_empty())
    {
        return Err("link requires a nonempty text cell".into());
    }
    // Use type-specific writer calls. In particular, text from imported data
    // must remain text even when it starts with '=' or looks like a URL.
    match (value, formula, result) {
        (Some(Value::Str(s)), None, None) => {
            check_text(s.as_str())?;
            if let Some(Value::Str(target)) = link {
                budget.hyperlinks += 1;
                const MAX_HYPERLINKS: usize = 0xFFFA;
                if budget.hyperlinks > MAX_HYPERLINKS {
                    return Err("worksheet exceeds 65530 hyperlinks".into());
                }
                let url = hyperlink(target.as_str())?.set_text(s.as_str());
                ws.write_url_with_format(r, c, url, &format)
            } else {
                ws.write_string_with_format(r, c, s.as_str(), &format)
            }
        }
        (Some(Value::Bool(b)), None, None) => {
            ws.write_boolean_with_format(r, c, *b, &format)
        }
        (Some(Value::None), None, None) => ws.write_blank(r, c, &format),
        (Some(v), None, None) => {
            let n = match date {
                Some(serial) => serial,
                None => number(v)?,
            };
            ws.write_number_with_format(r, c, n, &format)
        }
        (None, Some(Value::Str(expr)), result) => {
            let expr = crate::formula::validate(expr.as_str(), &budget.names)?;
            let mut f = Formula::new(expr);
            if let Some(result) = result {
                let cache = match result {
                    Value::Str(text) => {
                        check_text(text.as_str())?;
                        text.to_string()
                    }
                    Value::Bool(b) => b.to_string().to_uppercase(),
                    v => number(v)?.to_string(),
                };
                f = f.set_result(cache);
            }
            ws.write_formula_with_format(r, c, f, &format)
        }
        _ => {
            return Err("expected either value or formula with an optional result".into());
        }
    }
    .map_err(error)?;
    Ok(colspan)
}

/// Restrict the writer's broader URL support to web pages and email.
/// In particular, never turn local files or UNC paths into relationships.
fn hyperlink(target: &str) -> Result<Url> {
    if target.encode_utf16().count() > 2079 {
        return Err("link exceeds 2079 UTF-16 code units".into());
    }
    check_text(target)?;
    if target.chars().any(|c| c.is_control() || c.is_whitespace())
        || target.contains(['\\', '<', '>', '"'])
    {
        return Err("invalid character in link".into());
    }
    for suffix in target.split('%').skip(1) {
        if !suffix.get(..2).is_some_and(|hex| {
            hex.bytes().all(|b| b.is_ascii_hexdigit())
                && u8::from_str_radix(hex, 16).is_ok_and(|byte| !byte.is_ascii_control())
        }) {
            return Err("invalid escape in link".into());
        }
    }
    if let Some(web) = target
        .strip_prefix("https://")
        .or_else(|| target.strip_prefix("http://"))
    {
        let authority = web.split(['/', '?', '#']).next().unwrap_or_default();
        let host = match authority.rsplit_once(':') {
            Some((host, port)) if !authority.ends_with(']') => {
                if port.is_empty()
                    || !port.bytes().all(|b| b.is_ascii_digit())
                    || port.parse::<u16>().is_err()
                {
                    return Err("invalid link port".into());
                }
                host
            }
            _ => authority,
        };
        let ipv6 = host.strip_prefix('[').and_then(|h| h.strip_suffix(']'));
        if !valid_host(host)
            && ipv6.is_none_or(|h| h.parse::<std::net::Ipv6Addr>().is_err())
        {
            return Err("expected a valid link host without credentials".into());
        }
    } else if let Some(mail) = target.strip_prefix("mailto:") {
        let address = mail.split('?').next().unwrap_or_default();
        if !address.split_once('@').is_some_and(|(local, host)| {
            !local.is_empty() && !local.contains(['/', ':', '#']) && valid_host(host)
        }) {
            return Err("expected an email address in mailto link".into());
        }
    } else {
        return Err("expected an http://, https:// or mailto: link".into());
    }
    Ok(Url::new(target))
}

fn valid_host(host: &str) -> bool {
    host.strip_suffix('.').unwrap_or(host).split('.').all(|label| {
        !label.is_empty()
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label.chars().all(|c| c == '-' || c.is_alphanumeric())
    })
}

fn check_text(text: &str) -> Result<()> {
    if text.encode_utf16().count() > i16::MAX as usize {
        return Err("text exceeds 32767 UTF-16 code units".into());
    }
    if text.contains(['\u{fffe}', '\u{ffff}']) {
        return Err("invalid XML character".into());
    }
    Ok(())
}

fn color(value: &Value) -> Result<Color> {
    let hex = match value {
        Value::Color(c) => c.to_hex().to_string(),
        Value::Str(s) => s.to_string(),
        _ => return Err("expected a color".into()),
    };
    let digits = hex.strip_prefix('#').unwrap_or(&hex);
    if digits.len() != 6 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("expected an opaque RGB color".into());
    }
    u32::from_str_radix(digits, 16)
        .map(Color::RGB)
        .map_err(|err| err.to_string())
}

fn number(value: &Value) -> Result<f64> {
    match value {
        Value::Int(i) if i.unsigned_abs() < 1_000_000_000_000_000 => Ok(*i as f64),
        Value::Int(_) => Err("Excel integers exceeding 15 digits must be strings".into()),
        Value::Float(n) if n.is_finite() && !n.is_subnormal() => Ok(*n),
        Value::Float(_) => Err("number outside Excel's finite range".into()),
        Value::Decimal(d) => {
            let digits = d.to_string().replace(['.', '-'], "");
            if digits.trim_matches('0').len() > 15 {
                return Err("decimal exceeds 15 significant digits".into());
            }
            f64::try_from(*d).map_err(|err| err.to_string())
        }
        _ => Err(format!("expected a number, found {}", value.ty().short_name())),
    }
}

fn datetime(dt: &Datetime) -> Result<(f64, &'static str)> {
    let date = match (dt.year(), dt.month(), dt.day()) {
        (Some(year @ 1900..=9999), Some(month), Some(day)) => {
            Some(ExcelDateTime::from_ymd(year as u16, month, day).map_err(error)?)
        }
        (None, None, None) => None,
        _ => return Err("Excel dates require years between 1900 and 9999".into()),
    };
    if let (Some(h), Some(m), Some(s)) = (dt.hour(), dt.minute(), dt.second()) {
        if let Some(date) = date {
            let timestamp = date.and_hms(h.into(), m, s).map_err(error)?;
            return Ok((timestamp.to_excel(), "yyyy-mm-dd hh:mm:ss"));
        }
        let time = ExcelDateTime::from_hms(h.into(), m, s).map_err(error)?;
        return Ok((time.to_excel(), "hh:mm:ss"));
    }
    date.map(|d| (d.to_excel(), "yyyy-mm-dd"))
        .ok_or_else(|| "invalid date".into())
}
