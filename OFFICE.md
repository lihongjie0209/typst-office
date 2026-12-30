# Typst Office

Community fork of [Typst](https://github.com/typst/typst) with native
DOCX and XLSX export. Download a package from the
[releases page](https://github.com/lihongjie0209/typst-office/releases).
Extract it and run the following commands in the package directory. On
Windows use `./typst.exe`. Office and .NET are optional for compilation.

```sh
./typst compile --office-strict office.typ report.docx
./typst compile --office-strict sales.typ sales-report.xlsx
./typst compile --office-strict charts.typ dashboard.xlsx
```

- Word supports headings, footnotes, tables, links, a table of contents,
  page fields and common editable equations. Word paginates the file.
  Complex graphics and equations may become images. Dynamic running content
  and advanced layouts can lose information. Word page dimensions and
  margins must fit within 22 inches.
- Excel requires one `excel.workbook` per file. See `sales.typ` for formulas
  and `charts.typ` for four native single-series chart types. The local A1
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
