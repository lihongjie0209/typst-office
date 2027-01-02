# Excel workbooks in Typst

A spreadsheet source produces exactly one workbook at the document root.
Use ordinary Typst functions and arrays to generate rows from data. The
built-in excel module needs no import.

```typ
#excel.workbook(
  excel.sheet(
    "Orders", widths: (18, 12, 12), freeze-rows: 1, auto-filter: true,
    excel.row("ID", "Quantity", "Amount"),
    excel.row("00123", 4, excel.formula("B2*3", result: 12, number-format: "0.00")),
  ),
)
```

Build and test from the workspace root. The sales example includes a second
sheet with a cross-sheet total.

```sh
cargo build --locked --release -p typst-cli
target/release/typst compile --office-strict tests/xlsx/sales.typ sales.xlsx
python3 tests/office.py target/release/typst
```

* Pass sheets in order to `excel.workbook`. Each `excel.sheet` takes a unique
  name and rows. Configure `widths` in character units, `freeze-rows`,
  `freeze-columns` and `auto-filter`.
* Use `excel.row` with strings, numbers, booleans, datetimes or `none`.
  Keep identifiers and long account numbers as strings. A leading equals
  sign in a string stays literal.
* Wrap values in `excel.cell` to set `bold`, `italic`, `underline`, `font-color`,
  `fill-color`, `number-format`, `align`, `valign`, `wrap`, `rowspan` or `colspan`.
  Formulas accept the same options.
* Use `excel.formula` for trusted expressions with English function names and
  comma separators. Supply an accurate cached `result` for readers without
  calculation support. Excel performs recalculation. The writer checks
  operator placement, A1 bounds, worksheet names (including forward
  references), a function allowlist, and argument counts for common functions.
  Full Excel syntax, circular references and results are outside this check.
  Named ranges and omitted arguments are unsupported. Keep user input in
  value cells.
* The exporter limits expanded cells across the workbook to 2,000,000.
  Merges count toward this limit. Memory usage grows with workbook size.
  External data and macros are outside this interface.

Select the format by extension or with `-f xlsx`. The CLI rejects compiler
warnings with `--office-strict`. Library users can compile a
`typst_xlsx::XlsxDocument` and pass it to `typst_xlsx::xlsx`.

## Worksheet images

Use `images` on a sheet to embed PNG or JPEG bytes alongside charts.

```typ
#excel.workbook(excel.sheet("Report", excel.row("Sales"),
  images: (excel.image(read("mark.png", encoding: none),
    at: "F1", width: 48, alt: "Report mark"),),
))
```

The top left corner defaults to A1. Set either dimension in pixels to keep
the aspect ratio, both to stretch, or neither to keep the original size.
Each displayed dimension must be between 1 and 16,384 pixels. A workbook
supports up to 128 placements, 64 MiB of image data and 64 million source
pixels. See `tests/office-code/overview.typ` for a complete report.

## Editable charts

Add a tuple of charts to the sheet. The original single-range form remains supported. Supply
two same-length vertical ranges on that sheet and a distinct top-left anchor.
Use `column`, `bar`, `line`, `pie`, `area`, `stacked-column`, `stacked-bar`,
`doughnut`, `radar` or `scatter`. Declare every referenced cell. For scatter
charts both coordinates must be numbers, dates or formulas with numeric
cached results. See `tests/xlsx/chart-gallery.typ` for examples.
The workbook may contain up to 128 charts and 1,000,000 total points.
See `tests/xlsx/charts.typ` for a complete example.

```typ
#excel.workbook(excel.sheet(
  "Sales",
  charts: (excel.chart("column", "A2:A3", "B2:B3", at: "D2", title: "Sales"),),
  excel.row("Region", "Amount"),
  excel.row("East", 120),
  excel.row("West", 80),
))
```

## Named tables and multiple series

```typ
#excel.workbook(excel.sheet(
  "Sales",
  table: excel.table(
    name: "SalesData",
    data: ((region: "East", revenue: 12, cost: 7),
           (region: "West", revenue: 15, cost: 8)),
    columns: (
      (key: "region", title: "Region"),
      (key: "revenue", title: "Sales", format: "0.00", total: "sum"),
      (key: "cost", title: "Cost"),
    ),
  ),
  charts: (excel.chart("column", "A2:A3", (
    excel.series("Revenue", "B2:B3"),
    excel.series("Cost", "C2:C3"),
  ), at: "E2"),),
))
```

Use `table:` alone for one table, or `tables: (first, second)` to place
tables alongside positional rows. Each `excel.table` takes an optional
`at:` address for the top left header cell (default A1). Reserve space for
headers and totals. Explicit blanks and merged cells occupy space too.
Supply records with all selected keys. Columns follow declaration order.
Each table owns its filter, so omit sheet-level auto-filter. Names must be unique
across the workbook. Totals support sum, average, count, count-numbers,
min, max, std-dev and var. Excel recalculates totals on open. Charts reference
explicit cell ranges. Column, bar and line charts support up to 255 named
series. Pie charts accept one.

## Input rules and appearance

Attach arrays to `excel.sheet`, as in `tests/xlsx/rules.typ`.

- `validations: (excel.validation("A2:A4", choices: ("Yes", "No")),)`
  adds a dropdown. Inline choices have a combined 255 UTF-16 unit limit
  including separators. Use `min`, `max` and `integer: true` for numeric
  input. Validation ranges cannot overlap. Excel applies these rules on
  user input. The exporter does not check existing values against them.
- `conditions: (excel.condition("B2:B4", ">=", 80, fill-color: "#00FF00"),)`
  adds conditional formatting. Use font-color, fill-color or both.
- `heights` specifies row heights in points. The arrays `hidden-rows` and
  `hidden-columns` use one-based indices. Cells and formulas also accept
  `font-name`, numeric `font-size` in points, `border-color`, and `border`
  as a style string or a dictionary such as `(top: "thin", bottom: "double")`.


## Print layout

Pass a print configuration to `excel.sheet`. See `tests/office-code/ledger.typ`
for a complete example with a merged title and two tables.

```typ
#let setup = excel.print(
  paper: "a4", orientation: "landscape", area: "A1:G200",
  repeat-rows: "1:3", repeat-columns: "A:B", fit-width: 1, fit-height: 0,
)
```

Use `print: setup` on each relevant sheet. The print area is sheet-local.
Paper options are a3, a4, a5, letter, legal and tabloid. Choose portrait or
landscape. A zero page count allows as many pages as needed. For fixed
scaling, replace both fit settings with `scale:` from 10 to 400 percent.

Use absolute Typst lengths for `margins`, either a single value for all
four sides or a dictionary with `left`, `right`, `top`, `bottom`, `header`
and `footer`. Set `center-horizontally` or `center-vertically` to center
the printed area. Manual breaks follow the specified one-based row or
column indices. Excel ignores manual breaks in fit-to-page mode, so the
exporter rejects that combination.

```typ
#let print-layout = excel.print(
  paper: "a4", margins: (left: 15mm, right: 15mm, header: 8mm),
  header: "&LQuarterly report&R&A", footer: "&C&P / &N",
  row-breaks: (40, 80), column-breaks: (12,), center-horizontally: true,
)
```

Excel header and footer controls include `&L`, `&C`, `&R` for alignment,
`&A` for sheet name, `&P` for page number and `&N` for total pages. Escape
literal ampersands as `&&`. Each string can have up to 255 UTF-16 units.
Header and footer pictures are unsupported.

## Positioned cells, range defaults and combination charts

```typ
#let highlight = (bold: true, fill-color: rgb("#e4f2f0"))
#excel.workbook(excel.sheet(
  "Sales",
  excel.row("Area", "Revenue", "Rate"),
  excel.row("East", 120, 0.4),
  excel.row("South", 150, 0.47),
  cells: (
    excel.at("A5", "Total"),
    excel.at("B5", excel.formula("SUM(B2:B3)", result: 270)),
  ),
  styles: (
    excel.style("A1:C1", highlight),
    excel.style("A5:B5", highlight),
    excel.style("C2:C3", (number-format: "0.0%",)),
  ),
  charts: (excel.chart("column", "A2:A3", (
    excel.series("Revenue", "B2:B3", color: rgb("#126686")),
    excel.series("Rate", "C2:C3", kind: "line", secondary: true,
      color: "#c85325", data-labels: true),
  ), at: "E2", legend: "bottom", x-title: "Area",
     y-title: "Revenue", y2-title: "Rate"),),
))
```

Use local A1 addresses in any order. Positioned cells accept the same data
as rows, including merged cells. Their footprints must be disjoint from
rows, other positioned cells and tables. Sheet-level filters cover rows.
An explicit blank occupies space. Formatting alone does not.

The last matching style supplies default properties. Cell properties
override individual defaults. A merge takes its style from its anchor.
Styles also format blank cells, so each addressed cell consumes part of
the workbook's two-million-cell budget in addition to actual writes.
Native table headers and totals use Excel's own table formatting.

Keep at least one column series. Line series share the primary axis unless
`secondary: true` is set. See `tests/office-code/dashboard.typ` for a report
that computes the ranges from a variable number of data records.

Use `color` on a named series for its fill, line or scatter markers. Supply
an opaque Typst color or six hexadecimal RGB digits with an optional `#`.
Set `data-labels: true` to display point values. Set `legend` on the chart
to `"left"`, `"right"`, `"top"` or `"bottom"`. Use `"none"` to hide it.
Use `x-title` and `y-title` for horizontal and vertical axes. Pie, doughnut
and radar charts reject axis titles. The right axis title `y2-title`
requires a secondary line series.

## Refreshable pivot tables

```typ
#excel.workbook(
  excel.sheet("Sales", table: excel.table(
    name: "Orders",
    data: ((area: "East", amount: 5), (area: "East", amount: 9)),
    columns: ((key: "area", title: "Region"), (key: "amount", title: "Sales")),
  )),
  excel.pivot("Summary", source: "Orders", rows: "Region", values: "Sales",
              aggregate: "sum"),
)
```

The pivot occupies a dedicated sheet. The source is a named table in the
same workbook. Select the row and value columns by their exact display
titles. Each column must contain either nonempty text or numbers throughout.
Group by text fields and aggregate numeric columns with `sum` (default),
`count`, `min`, `max` or `average`. The grand average uses all records. Group labels
differing only by case are rejected. Refresh in Excel after editing the
source table. The file contains the underlying data in its pivot cache.

Limits per pivot are 500,000 source cells, 100,000 groups and 16 MiB of
text. Each workbook allows 16 pivots and 2,000,000 cached cells in total.
The visible summary also counts toward the workbook cell budget.

## Multiple measures and a report filter

Use a single column title or an array of up to 64 measures. A measure
dictionary accepts `field`, optional `aggregate` and optional `title`.
The top-level aggregate is the default. Give repeated measures unique
titles that do not collide with source column names.

```typ
#let summary = excel.pivot(
  "Summary", source: "Sales", rows: "Region", filter: "Category",
  values: (
    "Revenue",
    (field: "Revenue", aggregate: "average", title: "Mean revenue"),
    (field: "Cost", aggregate: "max", title: "Highest cost"),
  ),
)
```

The optional report filter uses one other text column and starts with all
items selected. Multiple measures appear side by side. See
`tests/office-code/metrics.typ`. A pivot allows at most 2,000,000
record-measure pairs and 500,000 group-measure results.

### Multiple row and column fields

For example, `excel.pivot("Summary", source: "Orders", rows: ("Area", "City"),
columns: ("Year", "Category"), values: "Amount")` creates an editable
cross-tabulation. Use one to four distinct text fields per axis. Omit
`columns` to display up to 64 measures side by side for each row group.
For example, `rows: ("Area", "City"), values: ("Revenue", "Cost")`
shows both sums for every city within its area. With `columns`, choose
one measure. A separate report filter is optional. Blank cells
indicate missing combinations. Grand totals use the original records,
including when computing averages. Intermediate subtotals are disabled.
The initial grid is limited to 500,000 cells including headers and totals.
See `tests/xlsx/matrix.typ`.

## Links and notes

Use `excel.cell("Typst", link: "https://typst.app/", note: "Project site")`.
Only explicit links on nonempty text cells create hyperlinks. Supported
prefixes are `https://`, `http://` and `mailto:`. A plain URL remains text.
Both `excel.cell` and `excel.formula` accept a plain text `note` of up to
32,713 UTF-16 units. Excel displays these as classic notes.

## Protected input sheets

Use `protect: true` on the sheet and `locked: false` on editable cells or
range styles. Locked cells are the default. Use `hidden-formula: true` on
formula cells to hide their expressions in Excel's formula bar. To allow
sorting unlocked ranges or using existing filters on a protected sheet,
set `allow-sort: true` or `allow-filter: true`. Protection has no password
and does not encrypt the contents. See `tests/office-code/analysis.typ`.
