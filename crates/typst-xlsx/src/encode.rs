//! Validate the workbook and serialize typed cells to `SpreadsheetML`.
use std::collections::HashSet;

use rust_xlsxwriter::{
    Chart, ChartType, Color, DocProperties, ExcelDateTime, Format, FormatAlign,
    FormatUnderline, Formula, Workbook, Worksheet, XlsxError, row_col_to_cell,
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
    for sheet in sheets {
        let Value::Dict(sheet) = sheet else { unreachable!() };
        let Ok(Value::Str(name)) = sheet.get("name") else { unreachable!() };
        let name = name.as_str();
        let ws = book.add_worksheet();
        ws.set_name(name).map_err(error)?;
        write_sheet(ws, sheet, &mut budget)
            .map_err(|err| format!("worksheet `{name}`: {err}"))?;
    }
    book.save_to_buffer().map_err(error)
}

#[derive(Default)]
struct Budget {
    names: HashSet<String>,
    cells: usize,
    formats: HashSet<Format>,
    charts: usize,
    points: usize,
}

fn write_sheet(ws: &mut Worksheet, sheet: &Dict, budget: &mut Budget) -> Result<()> {
    let mut freeze_rows = 0;
    let mut freeze_cols = 0;
    let mut filter = false;
    let mut rows = None;
    let mut charts = None;
    let mut widths = Vec::new();
    for (key, value) in sheet {
        match (key.as_str(), value) {
            ("name", _) => {}
            ("rows", Value::Array(array)) => rows = Some(array),
            ("freeze-rows", Value::Int(n)) if (0..ROWS as i64).contains(n) => {
                freeze_rows = *n as u32;
            }
            ("freeze-columns", Value::Int(n)) if (0..COLS as i64).contains(n) => {
                freeze_cols = *n as u16;
            }
            ("auto-filter", Value::Bool(enabled)) => filter = *enabled,
            ("charts", Value::Array(array)) => charts = Some(array),
            ("widths", Value::Array(array)) if array.len() <= COLS => {
                for (col, width) in array.iter().enumerate() {
                    let width = number(width)?;
                    if !(0.05..=255.).contains(&width) {
                        return Err(format!(
                            "invalid column width {width} at index {col}"
                        ));
                    }
                    ws.set_column_width(col as u16, width).map_err(error)?;
                    // Match the default Excel font's character-to-pixel conversion.
                    widths.push(if width < 1. {
                        (width * 12.).round() as usize
                    } else {
                        (width * 7.).round() as usize + 5
                    });
                }
            }
            _ => return Err(format!("unknown or invalid sheet property `{key}`")),
        }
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
        insert_charts(ws, charts, &widths, budget, &mut sources)?;
    }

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
            let span = write_cell(ws, row, col, cell, &mut free, budget, filter)
                .map_err(|err| {
                    format!("{}: {err}", row_col_to_cell(row as u32, col as u16))
                })?;
            // A chart may refer to a declared cell, including an explicit
            // blank, but not to padding inserted by a merge or a ragged row.
            if !sources.is_empty() {
                sources.remove(&(row, col));
            }
            col += span;
        }
        if row == 0 && filter && col == 0 {
            return Err("auto-filter needs a header row".into());
        }
        width = width.max(col);
    }
    if let Some(&(row, col)) = sources.iter().min() {
        return Err(format!(
            "chart range references missing cell {}",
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

fn insert_charts(
    ws: &mut Worksheet,
    charts: &Array,
    widths: &[usize],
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
            "bar" => ChartType::Bar,
            "line" => ChartType::Line,
            "pie" => ChartType::Pie,
            other => return Err(format!("unsupported chart type `{other}`")),
        };
        let categories = SeriesRange::parse(field("categories")?)?;
        let values = SeriesRange::parse(field("values")?)?;
        let at = field("at")?;
        let title = field("title")?;
        if spec.len() != 5 {
            return Err("unknown chart property".into());
        }
        let (row, col) = address(at)?;
        if !anchors.insert((row, col)) {
            return Err(format!("duplicate chart anchor `{at}`"));
        }
        // Native charts occupy 480 by 288 pixels. Both drawing anchors must
        // fit inside the grid, even when the source data is far to the left.
        let available = widths.get(col..).unwrap_or_default().iter().sum::<usize>()
            + (COLS - col.max(widths.len())) * 64;
        if available <= 480 || (ROWS - row) * 20 <= 288 {
            return Err(format!("chart at `{at}` would extend outside the worksheet"));
        }
        let count = values.last - values.first + 1;
        if count != categories.last - categories.first + 1 {
            return Err("chart categories and values must have equal length".into());
        }
        if count > 1_000_000 - budget.points {
            return Err("workbook exceeds 1000000 chart points".into());
        }
        budget.points += count;
        for range in [&categories, &values] {
            sources.extend((range.first..=range.last).map(|r| (r, range.col)));
        }
        let mut chart = Chart::new(kind);
        if !title.is_empty() {
            // The writer treats Sheet!A1 and formulas as live title references.
            if title.starts_with('=')
                || title.contains('!')
                || title.chars().any(char::is_control)
                || title.encode_utf16().count() > 255
            {
                return Err(
                    "expected a literal chart title of at most 255 characters".into()
                );
            }
            check_text(title)?;
            chart.title().set_name(title);
        }
        chart
            .add_series()
            .set_categories(categories.tuple(&name))
            .set_values(values.tuple(&name));
        ws.insert_chart(row as u32, col as u16, &chart).map_err(error)?;
    }
    Ok(())
}

fn write_cell(
    ws: &mut Worksheet,
    row: usize,
    col: usize,
    cell: &Value,
    free: &mut [usize],
    budget: &mut Budget,
    filter: bool,
) -> Result<usize> {
    let Value::Dict(props) = cell else {
        return Err("expected a cell dictionary".into());
    };
    let (mut colspan, mut rowspan) = (1, 1);
    let mut format = Format::new();
    for (key, value) in props {
        match (key.as_str(), value) {
            ("value" | "formula" | "result", _) => {}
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
            ("bold" | "italic" | "underline" | "wrap", Value::Bool(false)) => {}
            ("font-color", v) => format = format.set_font_color(color(v)?),
            ("fill-color", v) => format = format.set_background_color(color(v)?),
            ("number-format", Value::Str(s))
                if !s.is_empty() && s.encode_utf16().count() <= 255 =>
            {
                format = format.set_num_format(s.as_str());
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
    let right = col + colspan;
    let bottom = row + rowspan;
    if right > COLS || bottom > ROWS {
        return Err("cell span exceeds worksheet bounds".into());
    }
    if free[col..right].iter().any(|&next| next > row) {
        return Err("cell span overlaps a prior merged range".into());
    }
    free[col..right].fill(bottom);
    if colspan > (MAX_CELLS - budget.cells) / rowspan {
        return Err(format!("workbook exceeds {MAX_CELLS} expanded cells"));
    }
    budget.cells += colspan * rowspan;

    let value = props.get("value").ok();
    let formula = props.get("formula").ok();
    let result = props.get("result").ok();
    let mut date = None;
    if let Some(Value::Datetime(dt)) = value {
        let (serial, default) = datetime(dt)?;
        if !props.contains("number-format") {
            format = format.set_num_format(default);
        }
        date = Some(serial);
    }
    if !budget.formats.contains(&format) {
        budget.formats.insert(format.clone());
        if budget.formats.len() > 64_000 {
            return Err("workbook exceeds 64000 cell formats".into());
        }
    }

    let (r, c) = (row as u32, col as u16);
    if colspan > 1 || rowspan > 1 {
        if filter && row == 0 {
            return Err("cannot merge cells in the auto-filter header".into());
        }
        ws.merge_range(r, c, (bottom - 1) as u32, (right - 1) as u16, "", &format)
            .map_err(error)?;
    }
    // Use type-specific writer calls. In particular, text from imported data
    // must remain text even when it starts with '=' or looks like a URL.
    match (value, formula, result) {
        (Some(Value::Str(s)), None, None) => {
            check_text(s.as_str())?;
            ws.write_string_with_format(r, c, s.as_str(), &format)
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
