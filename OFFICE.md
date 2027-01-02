# Typst Office

See the [local read-only WASM demo](https://github.com/lihongjie0209/typst-office/tree/main/preview) for Word and Excel preview, including how to follow Typst watch output.

Community fork of [Typst](https://github.com/typst/typst) with native
DOCX and XLSX export. Download a package from the
[releases page](https://github.com/lihongjie0209/typst-office/releases).
Extract it and run the following commands in the package directory. On
Windows use `./typst.exe`. Office and .NET are optional for compilation.

```sh
./typst compile --office-strict review.typ report.docx
./typst compile review.typ report.pdf
./typst compile --office-strict ledger.typ accounts.xlsx
./typst compile --office-strict dashboard.typ metrics.xlsx
./typst compile --office-strict sections.typ chapters.docx
./typst compile --office-strict captions.typ figures.docx
./typst compile --office-strict analysis.typ orders.xlsx
./typst compile --office-strict chart-gallery.typ plots.xlsx
./typst compile mark.typ mark.png
./typst compile --office-strict memo.typ approval.docx
./typst compile memo.typ approval.pdf
./typst compile --office-strict metrics.typ comparison.xlsx
./typst compile --office-strict sales.typ sales-report.xlsx
./typst compile --office-strict charts.typ dashboard.xlsx
./typst compile --office-strict branded.typ summary.docx
./typst compile --office-strict enterprise.typ comparison.xlsx
./typst compile --office-strict rules.typ scorecard.xlsx
```

## Maintain styles and data in Typst

Edit `theme.typ` to change the primary color and title size across the report
and workbook. Edit `data.typ` to change the regions and amounts in both.
Compile `review.typ` for PDF or Word and `ledger.typ` for Excel. These four
source files work together without an external template. Install a Chinese
font for PDF text. In the repository, see [tests/office-code](https://github.com/lihongjie0209/typst-office/tree/main/tests/office-code).

The report uses Chinese heading numbers, explicit indentation and spacing.
The workbook places two native tables under a merged title and repeats the
first three rows on printed pages. Use the workbook for editing and the PDF
when the printed page layout must remain fixed.

For a second view of the same data, compile `dashboard.typ`. It places
totals by address, shares styles across ranges and plots sales and gross
margin on separate axes. The standalone `sections.typ` shows first and
even page headers, fixed line spacing and native chapter numbering.

Open `analysis.xlsx` in Excel and edit C2 on the first sheet. Use Refresh All
to recalculate the next three sheets from the native Orders table. The last
sheet demonstrates editable inputs and a protected formula. Its sample
values are independent of the Orders table. Worksheet protection prevents
accidental edits only. Anyone with the file can read the stored formulas.

Open `captions.docx` in Word and update fields after changing the figures.
The figure and table sequences are independent.

Compile `chapters.typ` to see Roman page numbers in the preface and a restart
at 1 in the main text. Compile `mark.typ` to `mark.png` before compiling
`overview.typ`. The workbook embeds the logo next to an editable combination
chart. Change C2 in Orders and refresh Summary to recalculate sales totals,
average sales and expenses by area and city.

## Demo layouts

The examples under `tests/office-code` double as regression fixtures.
Each application defines and maintains its own styles, signature placement,
print settings and report logic in Typst. The example helpers in
`components.typ` have no public API or compatibility guarantee.

For a minimal example of native Word columns and an editable text box,
compile `columns.typ`. In Excel, `matrix.typ` groups orders by two row
fields and two column fields. The About sheet shows a link and a cell note.

The memo uses a floating PNG in Word and Typst placement in PDF. Recompile
`mark.typ` after changing the theme to regenerate the graphic.

In `metrics.xlsx`, the first sheet has a page break after the third row.
The second sheet groups sales by region. Choose a product category in B1
to filter all four measures. After editing the source table, refresh the
pivot in Excel. See `metrics.typ` for the data and `components.typ` for
the measure definitions and print options.

## Compatibility

- Word supports headings, footnotes, tables, links, a table of contents,
  live decimal and Chinese heading numbering, REF and PAGEREF fields, and common editable
  equations. See fields.typ. Update fields in Word after reordering sections.
  Use `--docx-template company.docx` or a source-level `#docx.template` directive
  to import styles. See branded.typ and reference.docx for a named style example.
  Template content, numbering and themes are excluded. Word paginates the file.
  Complex graphics and equations may become images. Dynamic running content
  and advanced layouts can lose information. Word page dimensions and
  margins must fit within 22 inches.
- Excel requires one `excel.workbook` per file. See `sales.typ` for formulas
  and `charts.typ` for introductory chart examples and `chart-gallery.typ` for six more types. The enterprise example
  combines a named Excel table, a subtotal and a multi-series chart.
  The rules example illustrates validation, conditional colors and hidden rows. The local A1
  formula subset excludes external references and named ranges. Use ordinary
  values for imported data. Excel evaluates formulas.
- Strict mode fails on compiler warnings before file replacement. Check the
  exit code before distributing output. Inspect new templates with the fonts
  and desktop software used by the recipient.
- Desktop Word and Excel 16.0 can be tested on trusted examples with
  `./office-windows.ps1 -Directory .` in PowerShell. Regular Word editing and
  saving passed locally. Read-only Word automation with SaveAs2 and PDF
  export stalled on the test host. Use Typst's PDF target for fixed layouts.

## Validation

The archive includes a Microsoft Open XML SDK validation log. With the .NET
8 SDK installed, run `dotnet run --project openxml -- office.docx charts.xlsx`.
The checker reports Office 2016 schema and semantic errors. It does not verify
visual fidelity or formula results.

From the repository root build with `cargo build --release --locked -p typst-cli`
and run `python3 tests/office.py target/release/typst --openxml`. The example
sources are in tests/docx and tests/xlsx. See crates/typst-docx/README.md
and crates/typst-xlsx/README.md for the interfaces.
