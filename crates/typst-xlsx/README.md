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
  `fill-color`, `number-format`, `align`, `wrap`, `rowspan` or `colspan`.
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
  Pivot tables, external data and macros are outside this interface.

Select the format by extension or with `-f xlsx`. The CLI rejects compiler
warnings with `--office-strict`. Library users can compile a
`typst_xlsx::XlsxDocument` and pass it to `typst_xlsx::xlsx`.

## Editable charts

Add a tuple of charts to the sheet. Each chart has one data series. Supply
two same-length vertical ranges on that sheet and a distinct top-left anchor.
Use `column`, `bar`, `line` or `pie`. Declare every referenced cell in the rows.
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
