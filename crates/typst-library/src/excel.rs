//! Worksheet constructors. Preserve Typst values until XLSX export so a
//! string, a number, a date and a formula remain distinct in the workbook.

#![expect(clippy::too_many_arguments, reason = "cell styles are named Typst parameters")]
use crate::diag::{StrResult, bail};
use crate::foundations::{
    Array, Bytes, Dict, IntoValue, Module, Scope, ShowFn, Str, Value, dict, elem, func,
};

/// The native `excel` module.
pub(super) fn module() -> Module {
    let mut scope = Scope::deduplicating();
    scope.define_elem::<WorkbookElem>();
    scope.define_func::<sheet>();
    scope.define_func::<pivot>();
    scope.define_func::<print>();
    scope.define_func::<style>();
    scope.define_func::<chart>();
    scope.define_func::<image>();
    scope.define_func::<series>();
    scope.define_func::<table>();
    scope.define_func::<validation>();
    scope.define_func::<condition>();
    scope.define_func::<row>();
    scope.define_func::<at>();
    scope.define_func::<cell>();
    scope.define_func::<formula>();
    Module::new("excel", scope)
}

/// Creates a workbook for XLSX export.
///
/// Place a single workbook at the root of the document. Use `excel.sheet`
/// to declare each worksheet in the desired order.
#[elem(since = "unreleased")]
pub struct WorkbookElem {
    /// The worksheets in the workbook.
    #[variadic]
    #[parse(args.all::<Dict>()?.into_iter().map(Value::Dict).collect())]
    pub sheets: Array,
}

/// Reject a workbook in other output formats instead of losing its contents.
pub(crate) const WORKBOOK_UNSUPPORTED_RULE: ShowFn<WorkbookElem> = |elem, _, _| {
    bail!(
        elem.span(), "an Excel workbook requires XLSX export";
        hint: "choose a file name ending in `.xlsx` or pass `--format xlsx`";
    )
};

/// Creates a dedicated summary worksheet with a native Excel pivot table.
///
/// The source must be a named `excel.table` in this workbook. Select the
/// group and measure by their column titles, even when the titles differ
/// from the original record keys.
#[func(since = "unreleased")]
pub fn pivot(
    /// The name of the new summary worksheet.
    name: Str,
    /// The source table name.
    #[named]
    source: Option<Str>,
    /// One text field title or an array of up to four titles for nested
    /// row groups. Omit `columns` to show multiple measures side by side.
    #[named]
    rows: Option<Value>,
    /// Optional text field title or array of up to four titles for column
    /// groups. This layout requires a single measure. Missing combinations
    /// are blank, and grand totals aggregate the underlying records.
    #[named]
    columns: Option<Value>,
    /// A numeric column title or a nonempty array of measures. Each measure
    /// is a column title or a dictionary with `field`, optional `aggregate`
    /// and optional `title`. For example, `("Amount", (field: "Amount",
    /// aggregate: "average", title: "Mean"))` displays two summaries.
    #[named]
    values: Option<Value>,
    /// An optional text column for the report filter. All items are
    /// selected when the workbook first opens.
    #[named]
    filter: Option<Str>,
    /// Default operation for measures without their own aggregate. Choose
    /// `"sum"`, `"count"`, `"average"`, `"min"` or `"max"`.
    #[named]
    #[default("sum".into())]
    aggregate: Str,
) -> StrResult<Dict> {
    let mut spec = dict! {
        "source" => source.ok_or("missing pivot source")?,
        "rows" => rows.ok_or("missing pivot rows")?,
        "values" => values.ok_or("missing pivot values")?,
        "aggregate" => aggregate,
    };
    if let Some(columns) = columns {
        spec.insert("columns".into(), columns);
    }
    if let Some(filter) = filter {
        spec.insert("filter".into(), Value::Str(filter));
    }
    Ok(dict! { "name" => name, "pivot" => spec })
}

/// Creates a named worksheet from rows.
#[func(since = "unreleased")]
pub fn sheet(
    /// The worksheet name.
    name: Str,
    /// Rows in display order.
    #[variadic]
    rows: Vec<Array>,
    /// Cells positioned with `excel.at`. Each cell and its merged area must
    /// be separate from all positional rows, tables and other cells.
    #[named]
    #[default]
    cells: Array,
    /// The number of rows to keep visible when scrolling.
    #[named]
    #[default(0)]
    freeze_rows: usize,
    /// The number of columns to keep visible when scrolling.
    #[named]
    #[default(0)]
    freeze_columns: usize,
    /// Column widths in character units, from left to right.
    #[named]
    #[default]
    widths: Array,
    /// Row heights in points, from the first row down.
    #[named]
    #[default]
    heights: Array,
    /// One-based indices of the rows to hide.
    #[named]
    #[default]
    hidden_rows: Array,
    /// One-based indices of the columns to hide.
    #[named]
    #[default]
    hidden_columns: Array,
    /// Whether to add filter controls to the first row.
    #[named]
    #[default(false)]
    auto_filter: bool,
    /// Enable worksheet protection against accidental edits. Anyone can
    /// turn off this protection without a password.
    #[named]
    #[default(false)]
    protect: bool,
    /// Allow sorting unlocked ranges on a protected worksheet.
    #[named]
    #[default(false)]
    allow_sort: bool,
    /// Allow using existing filters on a protected worksheet.
    #[named]
    #[default(false)]
    allow_filter: bool,
    /// Page setup and print ranges created with `excel.print`.
    #[named]
    print: Option<Dict>,
    /// Default cell styles created with `excel.style`.
    #[named]
    #[default]
    styles: Array,
    /// Floating pictures created with `excel.image`.
    #[named]
    #[default]
    images: Array,
    /// Native charts referencing cells in this worksheet.
    #[named]
    #[default]
    charts: Array,
    /// Input restrictions created with `excel.validation`.
    #[named]
    #[default]
    validations: Array,
    /// Conditional formatting rules created with `excel.condition`.
    #[named]
    #[default]
    conditions: Array,
    /// A single native data table. This replaces positional rows
    /// and supplies its own filter controls.
    #[named]
    table: Option<Dict>,
    /// Native tables positioned using `excel.table`'s `at` property. Their
    /// ranges must be separate from each other and any positional rows.
    /// Each table supplies its own filter controls.
    #[named]
    #[default]
    tables: Array,
) -> Dict {
    let mut props = dict! {
        "name" => name,
        "rows" => rows,
        "freeze-rows" => freeze_rows,
        "freeze-columns" => freeze_columns,
        "widths" => widths,
        "heights" => heights,
        "hidden-rows" => hidden_rows,
        "hidden-columns" => hidden_columns,
        "auto-filter" => auto_filter,
        "charts" => charts,
        "validations" => validations,
        "conditions" => conditions,
    };
    if !images.is_empty() {
        props.insert("images".into(), Value::Array(images));
    }
    if protect {
        props.insert("protect".into(), Value::Bool(true));
    }
    if allow_sort {
        props.insert("allow-sort".into(), Value::Bool(true));
    }
    if allow_filter {
        props.insert("allow-filter".into(), Value::Bool(true));
    }
    if !styles.is_empty() {
        props.insert("styles".into(), Value::Array(styles));
    }
    if !cells.is_empty() {
        props.insert("cells".into(), Value::Array(cells));
    }
    if let Some(settings) = print {
        props.insert("print".into(), Value::Dict(settings));
    }
    if !tables.is_empty() {
        props.insert("tables".into(), Value::Array(tables));
    }
    if let Some(spec) = table {
        props.insert("table".into(), Value::Dict(spec));
    }
    props
}

/// Embed a floating PNG or JPEG image in a worksheet. Use
/// `read("logo.png", encoding: none)` for file data. Set one dimension to
/// preserve the aspect ratio, both for an exact size, or neither for native pixels.
#[func(since = "unreleased")]
pub fn image(
    /// The encoded picture.
    data: Bytes,
    /// The top left cell anchor.
    #[named]
    #[default("A1".into())]
    at: Str,
    /// Display width in pixels.
    #[named]
    width: Option<usize>,
    /// Display height in pixels.
    #[named]
    height: Option<usize>,
    /// Alternative text for screen readers.
    #[named]
    #[default]
    alt: Str,
) -> Dict {
    let mut spec = dict! { "data" => data, "at" => at, "alt" => alt };
    if let Some(w) = width {
        spec.insert("width".into(), w.into_value());
    }
    if let Some(h) = height {
        spec.insert("height".into(), h.into_value());
    }
    spec
}

/// Creates a named Excel table from records and an ordered column list.
///
/// Each column selects a record field with `key`. Its optional `title`,
/// `format`, and `total` set the heading, number format and subtotal
/// function. A subtotal can be `"sum"`, `"average"`, `"min"`, `"max"`,
/// `"count"`, `"count-numbers"`, `"std-dev"` or `"var"`.
#[func(since = "unreleased")]
pub fn table(
    /// A nonempty array of dictionaries with a value for every selected key.
    #[named]
    data: Option<Array>,
    /// The columns to display, in order.
    #[named]
    columns: Option<Array>,
    /// A unique workbook-wide Excel table name.
    #[named]
    name: Option<Str>,
    /// The top left cell of the header row, in local A1 notation.
    #[named]
    #[default("A1".into())]
    at: Str,
) -> StrResult<Dict> {
    Ok(dict! {
        "data" => data.ok_or("missing table data")?,
        "columns" => columns.ok_or("missing table columns")?,
        "name" => name.ok_or("missing table name")?,
        "at" => at,
    })
}

/// Set default formatting for a local cell or rectangular range.
/// The last matching range wins. Explicit cell properties override defaults.
#[func(since = "unreleased")]
pub fn style(
    /// A local address or range such as `"A2:C8"`.
    range: Str,
    /// Formatting properties accepted by `excel.cell`, without a value or spans.
    properties: Dict,
) -> Dict {
    dict! { "range" => range, "properties" => properties }
}

/// Configures page setup for a worksheet.
///
/// Use either a fixed percentage or page counts. When only one page
/// count is given, the other dimension can span as many pages as needed.
#[func(since = "unreleased")]
pub fn print(
    /// One of `"a3"`, `"a4"`, `"a5"`, `"letter"`, `"legal"`, or `"tabloid"`.
    #[named]
    paper: Option<Str>,
    /// Either `"portrait"` or `"landscape"`.
    #[named]
    orientation: Option<Str>,
    /// A local cell or rectangular range, for example `"A1:G20"`.
    #[named]
    area: Option<Str>,
    /// Rows to repeat at the top of each page, for example `"1:2"`.
    #[named]
    repeat_rows: Option<Str>,
    /// Columns to repeat on the left of each page, for example `"A:B"`.
    #[named]
    repeat_columns: Option<Str>,
    /// Number of pages across, or zero for automatic.
    #[named]
    fit_width: Option<i64>,
    /// Number of pages down, or zero for automatic.
    #[named]
    fit_height: Option<i64>,
    /// A fixed percentage from 10 to 400.
    #[named]
    scale: Option<i64>,
    /// An Excel header string. Use `&L`, `&C`, or `&R` to select the left,
    /// center, or right section, `&A` for the sheet name and `&&` for an ampersand.
    #[named]
    header: Option<Str>,
    /// An Excel footer string using the same controls as the header.
    /// For example, `"&C&P / &N"` shows the page number and total pages.
    #[named]
    footer: Option<Str>,
    /// An absolute length for all four margins, or a dictionary of lengths
    /// for `left`, `right`, `top`, `bottom`, `header`, and `footer`.
    #[named]
    margins: Option<Value>,
    /// Insert page breaks after these one-based rows. Manual breaks cannot
    /// be combined with fitting the sheet to a specific number of pages.
    #[named]
    row_breaks: Option<Array>,
    /// Insert page breaks after these one-based columns.
    #[named]
    column_breaks: Option<Array>,
    /// Center the printed content horizontally.
    #[named]
    center_horizontally: Option<bool>,
    /// Center the printed content vertically.
    #[named]
    center_vertically: Option<bool>,
) -> Dict {
    let mut props = Dict::new();
    for (name, value) in [
        ("paper", paper.map(Value::Str)),
        ("orientation", orientation.map(Value::Str)),
        ("area", area.map(Value::Str)),
        ("repeat-rows", repeat_rows.map(Value::Str)),
        ("repeat-columns", repeat_columns.map(Value::Str)),
        ("fit-width", fit_width.map(Value::Int)),
        ("fit-height", fit_height.map(Value::Int)),
        ("scale", scale.map(Value::Int)),
        ("header", header.map(Value::Str)),
        ("footer", footer.map(Value::Str)),
        ("margins", margins),
        ("row-breaks", row_breaks.map(Value::Array)),
        ("column-breaks", column_breaks.map(Value::Array)),
        ("center-horizontally", center_horizontally.map(Value::Bool)),
        ("center-vertically", center_vertically.map(Value::Bool)),
    ] {
        if let Some(value) = value {
            props.insert(name.into(), value);
        }
    }
    props
}

/// Restricts new entries in a worksheet range using an Excel validation rule.
///
/// Use either a dropdown list or one or both inclusive numeric bounds.
#[func(since = "unreleased")]
pub fn validation(
    /// A cell or rectangular range, for example `"A2:A20"`.
    range: Str,
    /// A non-empty list of literal strings without commas.
    #[named]
    choices: Option<Array>,
    /// The smallest allowed number.
    #[named]
    min: Option<Value>,
    /// The largest allowed number.
    #[named]
    max: Option<Value>,
    /// Restrict input to whole numbers.
    #[named]
    #[default(false)]
    integer: bool,
) -> Dict {
    let mut props = dict! { "range" => range, "integer" => integer };
    for (name, value) in
        [("choices", choices.map(Value::Array)), ("min", min), ("max", max)]
    {
        if let Some(value) = value {
            props.insert(name.into(), value);
        }
    }
    props
}

/// Colors worksheet cells that satisfy a numeric comparison.
#[func(since = "unreleased")]
pub fn condition(
    /// A cell or rectangular range, for example `"B2:B20"`.
    range: Str,
    /// One of `"="`, `"!="`, `"<"`, `"<="`, `">"` or `">="`.
    operator: Str,
    /// The number to compare against.
    value: Value,
    /// The text color to apply when the condition holds.
    #[named]
    font_color: Option<Value>,
    /// The fill color to apply when the condition holds.
    #[named]
    fill_color: Option<Value>,
) -> Dict {
    let mut props = dict! {
        "range" => range,
        "operator" => operator,
        "value" => value,
    };
    for (name, value) in [("font-color", font_color), ("fill-color", fill_color)] {
        if let Some(value) = value {
            props.insert(name.into(), value);
        }
    }
    props
}

/// Creates a named data series for an Excel chart.
#[func(since = "unreleased")]
pub fn series(
    /// The literal series name shown in the legend.
    name: Str,
    /// A single-column range on the containing worksheet.
    values: Str,
    /// On a column chart, use `"line"` to overlay a line on the columns.
    /// At least one series must remain a column.
    #[named]
    kind: Option<Str>,
    /// Plot this line against a separate value axis on the right.
    #[named]
    #[default(false)]
    secondary: bool,
    /// An opaque color or six-digit RGB hex string for this series.
    #[named]
    color: Option<Value>,
    /// Display each data point's value.
    #[named]
    #[default(false)]
    data_labels: bool,
) -> Dict {
    let mut props = dict! {
        "name" => name,
        "values" => values,
    };
    if let Some(kind) = kind {
        props.insert("kind".into(), Value::Str(kind));
    }
    if let Some(color) = color {
        props.insert("color".into(), color);
    }
    if data_labels {
        props.insert("data-labels".into(), Value::Bool(true));
    }
    if secondary {
        props.insert("secondary".into(), Value::Bool(true));
    }
    props
}

/// Creates an editable Excel chart with one or more data series.
///
/// The categories and values must be single-column ranges of the same
/// length on the containing worksheet, for example `"A2:A4"` and `"B2:B4"`.
#[func(since = "unreleased")]
pub fn chart(
    /// The chart type. Supported types are `"column"`, `"stacked-column"`,
    /// `"bar"`, `"stacked-bar"`, `"line"`, `"area"`, `"pie"`, `"doughnut"`,
    /// `"radar"` and `"scatter"`.
    kind: Str,
    /// Cell range containing the category labels. Scatter charts use this
    /// range for X coordinates and the series values for Y coordinates.
    /// Each coordinate must be numeric. Formulas require a numeric cached result.
    categories: Str,
    /// A single range string or an array of 1 to 255 named series such as
    /// `(excel.series("Revenue", "B2:B4"), excel.series("Cost", "C2:C4"))`.
    /// Pie charts take exactly one series.
    values: Value,
    /// The cell at the chart's top left corner.
    #[named]
    #[default("E2".into())]
    at: Str,
    /// The chart's literal title.
    #[named]
    #[default]
    title: Str,
    /// Legend position ("left", "right", "top", "bottom") or "none" to hide it.
    #[named]
    legend: Option<Str>,
    /// Horizontal axis title. Pie, doughnut and radar charts reject axis titles.
    #[named]
    x_title: Option<Str>,
    /// Vertical axis title. Pie, doughnut and radar charts reject axis titles.
    #[named]
    y_title: Option<Str>,
    /// Right axis title for a combination chart with a secondary line.
    #[named]
    y2_title: Option<Str>,
) -> Dict {
    let mut props = dict! {
        "kind" => kind,
        "categories" => categories,
        "values" => values,
        "at" => at,
        "title" => title,
    };
    for (name, value) in [
        ("legend", legend),
        ("x-title", x_title),
        ("y-title", y_title),
        ("y2-title", y2_title),
    ] {
        if let Some(value) = value {
            props.insert(name.into(), Value::Str(value));
        }
    }
    props
}

/// Creates a row from plain values, styled cells or formulas.
#[func(since = "unreleased")]
pub fn row(
    /// The cells, in order. A plain string is always literal, even if it
    /// starts with an equals sign.
    #[variadic]
    cells: Vec<Value>,
) -> Array {
    cells.into_iter().map(as_cell).collect()
}

/// Places a cell at a fixed address without inserting any padding cells.
#[func(since = "unreleased")]
pub fn at(
    /// The top left cell in local A1 notation, for example `"D3"`.
    position: Str,
    /// A plain value, styled cell or formula, just as in `excel.row`.
    value: Value,
) -> Dict {
    dict! {
        "at" => position,
        "cell" => as_cell(value),
    }
}

fn as_cell(value: Value) -> Value {
    match value {
        Value::Dict(_) => value,
        _ => Value::Dict(dict! { "value" => value }),
    }
}

// Share the style arguments and their reflection metadata across both
// constructors, while keeping cached results exclusive to formulas.
macro_rules! styled_cell {
    ($name:ident, $doc:literal, $arg:ident: $ty:ty => $key:literal $(, $result:ident)? $(; $link:ident)?) => {
        #[doc = $doc]
        #[func(since = "unreleased")]
        pub fn $name(
            /// The cell's contents.
            $arg: $ty,
            $(
                /// A cached value for applications that do not evaluate formulas.
                #[named]
                $result: Option<Value>,
            )?
            $(
                /// An explicit HTTP, HTTPS or mailto link. The cell must contain
                /// nonempty text, which serves as the display label.
                #[named]
                $link: Option<Str>,
            )?
            /// A plain-text Excel note attached to this cell.
            #[named]
            note: Option<Str>,
            /// Use bold text.
            #[named]
            bold: Option<bool>,
            /// Use italic text.
            #[named]
            italic: Option<bool>,
            /// Underline the cell text.
            #[named]
            underline: Option<bool>,
            /// The font family name.
            #[named]
            font_name: Option<Str>,
            /// The font size in points, given as a number.
            #[named]
            font_size: Option<Value>,
            /// The border style for all sides or a dictionary of side styles.
            #[named]
            border: Option<Value>,
            /// An opaque color or RGB hex string for the specified borders.
            #[named]
            border_color: Option<Value>,
            /// A text color or RGB hex string.
            #[named]
            font_color: Option<Value>,
            /// A background color or RGB hex string.
            #[named]
            fill_color: Option<Value>,
            /// The Excel number format string.
            #[named]
            number_format: Option<Str>,
            /// Horizontal alignment.
            #[named]
            align: Option<Str>,
            /// Vertical alignment: top, center or bottom.
            #[named]
            valign: Option<Str>,
            /// Wrap text within the cell.
            #[named]
            wrap: Option<bool>,
            /// Whether a protected worksheet prevents edits to this cell.
            /// Excel locks cells by default.
            #[named]
            locked: Option<bool>,
            /// Hide the formula in the formula bar while the sheet is
            /// protected. The file still contains the formula.
            #[named]
            hidden_formula: Option<bool>,
            /// Number of columns spanned by the cell.
            #[named]
            colspan: Option<usize>,
            /// Number of rows spanned by the cell.
            #[named]
            rowspan: Option<usize>,
        ) -> Dict {
            let mut props = dict! { $key => $arg };
            for (name, value) in [
                $(("result", $result),)?
                $(("link", $link.map(IntoValue::into_value)),)?
                ("note", note.map(IntoValue::into_value)),
                ("bold", bold.map(IntoValue::into_value)),
                ("italic", italic.map(IntoValue::into_value)),
                ("underline", underline.map(IntoValue::into_value)),
                ("font-name", font_name.map(IntoValue::into_value)),
                ("font-size", font_size),
                ("border", border),
                ("border-color", border_color),
                ("font-color", font_color),
                ("fill-color", fill_color),
                ("number-format", number_format.map(IntoValue::into_value)),
                ("align", align.map(IntoValue::into_value)),
                ("valign", valign.map(IntoValue::into_value)),
                ("wrap", wrap.map(IntoValue::into_value)),
                ("locked", locked.map(Value::Bool)),
                ("hidden-formula", hidden_formula.map(Value::Bool)),
                ("colspan", colspan.map(IntoValue::into_value)),
                ("rowspan", rowspan.map(IntoValue::into_value)),
            ] {
                if let Some(value) = value {
                    props.insert(name.into(), value);
                }
            }
            props
        }
    };
}

styled_cell!(cell, "Creates a styled cell from a literal value.", value: Value => "value"; link);
styled_cell!(formula, "Creates a cell with a live Excel formula.", expr: Str => "formula", result);
