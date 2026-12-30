# Editable Word export

Build the CLI from the workspace root and compile a report.

```sh
cargo build --locked --release -p typst-cli
target/release/typst compile --office-strict tests/docx/office.typ report.docx
python3 tests/office.py target/release/typst
```

The CLI selects DOCX by extension or with `-f docx`. Use `--target docx` for
queries. Templates can branch on `context target() == "docx"`. Library users
can compile a `typst_docx::DocxDocument` and pass it to `typst_docx::docx`.

The exporter converts realized content into Word paragraphs, heading styles,
formatted runs, lists, links, bookmarks, footnotes, images and tables. Tables
support explicit column widths, merged cells, fills, borders and repeated
header rows. Common equations use editable Office Math, including fractions, binomial
coefficients, roots, matrices, braces, limits and prescripts. Page dimensions,
margins, manual breaks, static headers and footers, standard page numbering
and a table of contents are supported. Update fields in Word after editing.

Word limits page width, height and margins to 22 inches each. The exporter
rejects out-of-range dimensions before writing a file. Word paginates the result. Automatic widths, line breaks and font substitution
can change the layout. Page ranges and queries that depend on future Word
page numbers are unavailable. Heading numbers and reference text are resolved
during compilation. Dynamic running content and advanced typography have
limited support. Some drawings, SVGs and equations become PNGs with a warning.
Unsupported content can be simplified or omitted. Review each new template
in the target application before deploying it.

Use `--office-strict` to reject compiler warnings before replacing an output
file. This cannot detect every visual difference. Keep a separate PDF export
when fixed pagination matters.

Several regression cases and the styles, math and table-header fixtures come
from typst-more (5f173f4). See `tests/docx/LICENSE.typst-more`.
