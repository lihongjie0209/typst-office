// Shared design choices. Both output formats accept Typst colors.
#let primary = rgb("#17566b")
#let ink = rgb("#173049")
#let tint = rgb("#e4f2f0")
#let title = (size: 16pt, weight: "bold", fill: primary, tracking: 0.5pt)
#let banner = (
  font-size: title.size.pt(), bold: true, font-color: white,
  fill-color: title.fill, valign: "center", align: "center",
)

#let report(body) = {
  set page(paper: "a4", margin: 25mm, numbering: "1 / 1",
           header: align(right, text(9pt, fill: primary, tracking: 1pt)[运营分析 / 季报]))
  set text(lang: "zh", size: 12pt, fill: ink)
  set par(first-line-indent: (amount: 2em, all: true), leading: 6pt,
          spacing: 8pt, justify: true)
  set heading(numbering: "一、")
  show heading: set text(..title)
  body
}
