//! Worksheet constructors. Preserve Typst values until XLSX export so a
//! string, a number, a date and a formula remain distinct in the workbook.

#![expect(clippy::too_many_arguments, reason = "cell styles are named Typst parameters")]
use crate::diag::bail;
use crate::foundations::{
    Array, Dict, IntoValue, Module, Scope, ShowFn, Str, Value, dict, elem, func,
};

/// The native `excel` module.
pub(super) fn module() -> Module {
    let mut scope = Scope::deduplicating();
    scope.define_elem::<WorkbookElem>();
    scope.define_func::<sheet>();
    scope.define_func::<chart>();
    scope.define_func::<row>();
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

/// Creates a named worksheet from rows.
#[func(since = "unreleased")]
pub fn sheet(
    /// The worksheet name.
    name: Str,
    /// Rows in display order.
    #[variadic]
    rows: Vec<Array>,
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
    /// Whether to add filter controls to the first row.
    #[named]
    #[default(false)]
    auto_filter: bool,
    /// Native charts referencing cells in this worksheet.
    #[named]
    #[default]
    charts: Array,
) -> Dict {
    dict! {
        "name" => name,
        "rows" => rows,
        "freeze-rows" => freeze_rows,
        "freeze-columns" => freeze_columns,
        "widths" => widths,
        "auto-filter" => auto_filter,
        "charts" => charts,
    }
}

/// Creates an editable Excel chart with one data series.
///
/// The categories and values must be single-column ranges of the same
/// length on the containing worksheet, for example `"A2:A4"` and `"B2:B4"`.
#[func(since = "unreleased")]
pub fn chart(
    /// The chart type, one of `"column"`, `"bar"`, `"line"` or `"pie"`.
    kind: Str,
    /// Cell range containing the category labels.
    categories: Str,
    /// Cell range containing the series values.
    values: Str,
    /// The cell at the chart's top left corner.
    #[named]
    #[default("E2".into())]
    at: Str,
    /// The chart's literal title.
    #[named]
    #[default]
    title: Str,
) -> Dict {
    dict! {
        "kind" => kind,
        "categories" => categories,
        "values" => values,
        "at" => at,
        "title" => title,
    }
}

/// Creates a row from plain values, styled cells or formulas.
#[func(since = "unreleased")]
pub fn row(
    /// The cells, in order. A plain string is always literal, even if it
    /// starts with an equals sign.
    #[variadic]
    cells: Vec<Value>,
) -> Array {
    cells
        .into_iter()
        .map(|v| match v {
            Value::Dict(_) => v,
            _ => Value::Dict(dict! { "value" => v }),
        })
        .collect()
}

// Share the style arguments and their reflection metadata across both
// constructors, while keeping cached results exclusive to formulas.
macro_rules! styled_cell {
    ($name:ident, $doc:literal, $arg:ident: $ty:ty => $key:literal $(, $result:ident)?) => {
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
            /// Use bold text.
            #[named]
            bold: Option<bool>,
            /// Use italic text.
            #[named]
            italic: Option<bool>,
            /// Underline the cell text.
            #[named]
            underline: Option<bool>,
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
            /// Wrap text within the cell.
            #[named]
            wrap: Option<bool>,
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
                ("bold", bold.map(IntoValue::into_value)),
                ("italic", italic.map(IntoValue::into_value)),
                ("underline", underline.map(IntoValue::into_value)),
                ("font-color", font_color),
                ("fill-color", fill_color),
                ("number-format", number_format.map(IntoValue::into_value)),
                ("align", align.map(IntoValue::into_value)),
                ("wrap", wrap.map(IntoValue::into_value)),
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

styled_cell!(cell, "Creates a styled cell from a literal value.", value: Value => "value");
styled_cell!(formula, "Creates a cell with a live Excel formula.", expr: Str => "formula", result);
