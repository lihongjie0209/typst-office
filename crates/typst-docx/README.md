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
page numbers are unavailable. For consecutive decimal or Chinese heading numbers such as `1.1`, `一、` and `一.一`, Word manages
up to nine levels. Custom numbering and incompatible counter changes retain
the Typst text. Word refreshes supported heading references with REF and
page references with PAGEREF. Readers that skip field updates may show a
question mark for an unresolved page number. Dynamic running content and advanced typography have
limited support. Some drawings, SVGs and equations become PNGs with a warning.
Unsupported content can be simplified or omitted. Review each new template
in the target application before deploying it.

Use `--office-strict` to reject compiler warnings before replacing an output
file. This cannot detect every visual difference. Keep a separate PDF export
when fixed pagination matters.

Several regression cases and the styles, math and table-header fixtures come
from typst-more (5f173f4). See `tests/docx/LICENSE.typst-more`.


## Styles in Typst source

Use a shared Typst module with ordinary set and show rules. See
`tests/office-code/theme.typ` and `review.typ`.

```typ
#set text(size: 12pt, tracking: 0.5pt)
#set par(first-line-indent: (amount: 2em, all: true), leading: 6pt,
         spacing: 8pt, justify: true)
#set heading(numbering: "一、")
#show heading: set text(size: 16pt, fill: rgb("#17566b"))
= 项目概况
第一段正文。
```

For body paragraphs, spacing applies before and after the paragraph. Word
uses font size plus leading as a minimum line height so tall content can
expand. A simple first-line indent applies to consecutive paragraphs.
Use `all: true` for the first paragraph too. List markers keep their own
indentation. Font lists map to Word's Latin and East Asian slots based on
representative character coverage. Install the intended fonts on both hosts.
Nested references with a Chinese enumeration comma retain clickable text
because a Word field update can remove internal punctuation.

## Reuse Word styles

Supply a DOCX file with `--docx-template company.docx` or declare it once in
the source. The compiler tracks template changes through watch and --deps.
A relative CLI path uses the working directory. A source path resolves from
the declaring Typst file within the project or its package.

```typ
#docx.template("company.docx")
#set heading(numbering: "1.1")
= Revenue <revenue>
#docx.style("Notice")[Results are provisional.]
See @revenue on #ref(<revenue>, form: "page").
```

Use the paragraph style ID or its exact display name. The directive accepts
one or more plain paragraphs. Unknown styles fail compilation. On other
targets the body remains visible and the template is ignored. Explicit Typst
run formatting can override inherited values. The Rust entry point
`docx_with_template` accepts a borrowed DOCX byte slice.

The importer reads only word/styles.xml (up to 4 MiB uncompressed from a
package up to 64 MiB). It merges supported paragraph and character properties
with built-in defaults. It omits themes, table styles, headers, footers,
numbering definitions, macros, relationships and body content. Use literal
colors and font names when theme resolution matters. This feature creates
a fresh document and cannot replace placeholders in existing body text.

## Sections and exact spacing

```typ
#set page(header: [Quarterly report], numbering: "1 / 1")
#set heading(numbering: "第1章")
#docx.section(first-header: [Draft], first-footer: none, even-header: [Finance])
= Scope
#docx.par(line: 24pt, before: 4pt, after: 8pt)[Reporting period]
#docx.section()
= Appendix
```

Use `docx.section` at the document root. The next top-level content starts
a section. All four slots (first and even headers and footers) default
to `auto`, which copies the regular header or footer, including live page
numbers. Use `none` for a blank slot. A new call resets all overrides.
Other output formats ignore the section directive.

```typ
#set page(numbering: "1 / 1")
#docx.section(page-start: 1, page-format: "lower-roman")
= Preface
#docx.section(start: "odd-page", page-start: 1, page-format: "decimal")
= Chapter One
#docx.section(start: "continuous")
#set page(columns: 2)
Two columns begin here.
```

`start` accepts `"next-page"` (default), `"odd-page"`, `"even-page"`, or
`"continuous"`. Only continuous sections preserve a preceding hard page
break. Word may still move a continuous section to another page when the
paper size or orientation changes.

`page-start` restarts numbering at an integer from 0 through 32767.
Omit it to continue counting. `page-format` accepts `"decimal"`,
`"lower-roman"`, `"upper-roman"`, `"lower-letter"`, or `"upper-letter"`.
It overrides the current page field only. The total page field still uses
the second part of the numbering pattern. These native Word settings do
not add a visible page number unless page numbering is enabled.

Use `#set docx.par(line: 24pt)` for a document default or wrap body
paragraphs to change only a specific passage. An explicit line height is
exact and can clip tall equations. Omitted settings inherit paragraph
spacing. Non-Word targets keep the body and ordinary Typst spacing.

Common heading patterns include `第1章`, `第一章`, `（一）`, `(1)` and
`一.1`. When Word cannot reliably strip punctuation from a reference,
including ASCII parentheses, the reference remains clickable text.

## Caption fields and table pagination

Wrap an image or table in a numbered figure and reference its label.
See `tests/docx/captions.typ`. Word uses separate SEQ fields for ordinary
decimal figure and table numbers. REF fields point to the number in the
caption, including forward references. Refresh fields after rearranging
content. Custom numbering, other figure kinds and captions in footnotes
retain static results.

Fixed and page-relative row heights become exact Word heights and can
clip tall content. Use auto tracks to allow growth. A cell with
`breakable: false` prevents splitting its rows. Merged spans also request
that consecutive rows stay together. Word makes the final pagination
decision. Percentage insets use the spanned dimensions. Vertical insets
on flexible tracks use a one-line estimate per row.

## Pagination and anchored pictures

```typ
#set docx.par(widow-control: true)
#docx.par(keep-next: true)[Approval]
#docx.par(keep-lines: true)[Reviewer and date]
#docx.par(page-break-before: true)[Appendix]
#docx.float(x: 20pt, y: 10pt, wrap: "square")[#image("mark.png", width: 42pt)]
```

Pagination properties apply to body paragraphs. Explicit `false` overrides
inherited settings. A vertically merged row can still force `keep-next`.
Use `keep-lines` to keep lines in one paragraph together, and `keep-next`
to join consecutive paragraphs. In Word, widow control avoids leaving
one isolated line at the start or end of a page.

A float contains one image in the main story. Positive offsets run right
from the left margin and down from the anchor paragraph. Negative offsets
are allowed. Wrap modes are `square` (default), `top-bottom`, `none` (in front
of text) and `behind`. Other targets keep the body in normal flow. For a
separate PDF layout, see `tests/office-code/memo.typ` and `components.typ`.
Compile `mark.typ` to `mark.png` in that directory first.

## Columns and editable text boxes

Use `#set page(columns: 2)`, `#set columns(gutter: 20pt)` and
`#colbreak()` for equal-width Word columns. Word renders a requested
separator as a plain line. See `tests/docx/columns.typ`.

`#docx.textbox(width: 160pt, height: 45pt, x: 0pt, y: 120pt)[*Callout*]`
creates an editable floating shape. It accepts inline text formatting and
explicit line breaks. Keep the content short enough to fit the fixed height.
Links, images, tables and nested text boxes are unsupported inside the box.
Other output formats render its body in the normal text flow.
