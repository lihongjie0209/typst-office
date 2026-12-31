# typst-office

Compile Typst source to editable DOCX, XLSX and paged PDF in Rust. This community
fork embeds its compiler. It requires no CLI, Office installation or network access
at runtime. Use Rust 1.96 or newer.

```toml
[dependencies]
typst-office = "0.1"
```

```rust
use typst_office::{Compiler, Format};

let compiler = Compiler::new();
let docx = compiler.docx("= Report\nHello *World*!")?;
let pdf = compiler.pdf("= Report\nHello *World*!")?;
let xlsx = compiler.xlsx(r#"
  #excel.workbook(excel.sheet("Data", excel.row("Item", "Count"),
                                      excel.row("Books", 42)))
"#)?;
assert!(docx.starts_with(b"PK") && xlsx.starts_with(b"PK"));
assert!(pdf.starts_with(b"%PDF-"));

let result = compiler.compile("= Report", Format::Docx)?;
for message in result.warnings {
    eprintln!("{message}");
}
# Ok::<(), typst_office::Error>(())
```

Reuse a compiler across calls. The three convenience methods return bytes.
Use `compile` to inspect warnings before saving output. For XLSX supply a
single `excel.workbook` as the document body. See the
[Word](https://github.com/lihongjie0209/typst-office/tree/main/tests/docx)
and [Excel](https://github.com/lihongjie0209/typst-office/tree/main/tests/xlsx) examples.

Inputs live in a virtual project with `main.typ` as the entry point.
Use `add_file("data.csv", bytes)` for data, images and local imports, and
`add_font(bytes)` for additional fonts such as CJK fonts. Only bundled and
registered fonts are available. There is no package downloader or system clock.
Use trusted sources or isolate compilation and impose external resource limits.

This SDK uses the registry release of Krilla. Interactive PDF form fields
produce an error and PDF version ID metadata is omitted. Word can reflow
pages. Text boxes have fixed heights. Multi-axis Excel pivots take one measure.

The compiler is based on Typst Office v0.15.1-office.3. Its private implementation
crates use exact matching versions. Depend only on `typst-office` in applications.
