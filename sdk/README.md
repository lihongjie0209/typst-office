# typst-office

Compile Typst source to editable DOCX, XLSX and paged PDF in Rust. This community
fork embeds its compiler. It requires no CLI, Office installation or network access
at runtime. Use Rust 1.96 or newer.

```toml
[dependencies]
typst-office = "0.3"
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

Version 0.3 adds [Word section breaks and page numbering](https://github.com/lihongjie0209/typst-office/blob/main/tests/docx/chapters.typ)
and [Excel images, chart styling and grouped pivot measures](https://github.com/lihongjie0209/typst-office/blob/main/tests/office-code/overview.typ).
Supply `mark.png` through the project root or `add_file` for the workbook example.

## Binding application data

Use a Rust value implementing `serde::Serialize` or a `serde_json::Value`.
Values are passed as data and never interpolated into Typst source.

```rust
use typst_office::{Compiler, Format, compile_batch};
use serde::Serialize;

#[derive(Serialize)]
struct Report<'a> {
    title: &'a str,
    units: i64,
}

let compiler = Compiler::new();
let data = Report { title: "Orders", units: 42 };
let doc = compiler.source("= #sys.inputs.data.title\n#sys.inputs.data.units")
    .data(&data)?;
let sheet = compiler.source(r#"
    #let d = sys.inputs.data
    #excel.workbook(excel.sheet("Sales", excel.row(d.title, d.units)))
"#).data(&data)?;

let results = compile_batch(&[
    (doc.clone(), Format::Docx), (doc, Format::Pdf), (sheet, Format::Xlsx),
]);
for result in results {
    assert!(!result?.bytes.is_empty());
}
# Ok::<(), typst_office::Error>(())
```

Add `serde = { version = "1", features = ["derive"] }` for the struct example.
Use `.input("year", &2027)` to set `sys.inputs.year`. Each request owns its
inputs. Map keys must be strings. Integers must fit in i64 and floats must be
finite. Null becomes Typst `none`. A batch preserves order, including failures.
Use `compile_detailed` for file names, one-based lines and columns, and hints.

## Projects and fonts

```rust,no_run
use typst_office::Compiler;
let compiler = Compiler::builder()
    .root("./templates")
    .font_dir("./fonts")
    .system_fonts(true)
    .build()?;
let bytes = compiler.document("reports/annual.typ").data(&2027)?.docx()?;
# Ok::<(), typst_office::Error>(())
```

By default only explicitly registered files and bundled fonts are available.
The virtual file `main.typ` is reserved for in-memory documents. Use
`add_file("data.csv", bytes)` for data, images and local imports. Registered
files override files under the optional project root. Relative imports resolve
from the importing file. Disk files are read again for each export. A compiler
caches parsed sources by exact content, up to 64 entries and 4 MiB of source
text. Typst also maintains process-wide computation caches.

Use `add_font(bytes)` for individual fonts. Font directories take precedence
over discovered system fonts, followed by bundled fonts. Set the desired family
in Typst, for example `#set text(font: ("Noto Sans CJK SC", "Libertinus Serif"))`.
Supply your own CJK fonts. There is no package downloader or system clock.
Use trusted sources or isolate compilation and impose external resource limits.

This SDK uses the registry release of Krilla. Interactive PDF form fields
produce an error and PDF version ID metadata is omitted. Word can reflow
pages. Text boxes have fixed heights. Excel pivots with a column axis take one measure.

The compiler is based on the Typst Office fork of Typst 0.15.1. Its private implementation
crates use exact matching versions. Depend only on `typst-office` in applications.
