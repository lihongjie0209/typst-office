# Validate Office packages

Install .NET 8 SDK. The first run restores Microsoft's DocumentFormat.OpenXml
3.5.1 from NuGet. Run these commands from the repository root.

```sh
python3 tests/office.py target/release/typst --openxml
dotnet run --project tests/openxml -- report.docx sales.xlsx
```

The first command validates CLI fixtures and distinct packages captured from
standard output. The second checks existing files read-only. Each JSON line
contains a file name and either validation errors or an exception. A nonzero
exit status means at least one file failed. The validator targets Office 2016
with no error count limit. It reports schema and semantic constraints, including
the part URI and XML path when available. It cannot check visual fidelity,
formula results or every application-specific repair prompt.

Use the desktop acceptance script on Windows with the unpacked release fixtures
`office`, `math`, `math-extended`, `graphics`, `table-header`, `sales`, `types` and
`charts`, plus `fields`, `branded`, `enterprise` and `rules`. Pass their containing directory to `tests/office-windows.ps1`.
