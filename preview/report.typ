// Self-contained two-page PDF sample, using Typst's bundled fonts.
#let ink = rgb("#12344a")
#let jade = rgb("#087e73")
#let pale = rgb("#e5f3f1")
#set page(width: 188mm, height: 180mm, margin: 15mm,
  footer: context text(size: 9pt, fill: jade)[TYPST OFFICE #h(1fr) #counter(page).display("01 / 01", both: true)])
#set text(font: "Libertinus Serif", fill: ink, size: 12pt)
#let sales = (24, 32, 29, 42, 38, 51)
#let months = ("Jan", "Feb", "Mar", "Apr", "May", "Jun")
#let title(body) = [
  #text(size: 9pt, fill: jade, tracking: 1.4pt)[FIELD REPORT    /    H1]
  #v(6pt)
  #text(size: 28pt, weight: "bold", body)
  #v(5pt)
  #line(length: 100%, stroke: 0.7pt + jade)
  #v(8pt)
]
#title[Six months of sales]
#text(size: 16pt)[Revenue reached *#sales.sum() thousand* in the first half of the year.]
#v(10pt)
#grid(columns: sales.len() * (1fr,), gutter: 6pt, align: center + bottom,
  ..sales.enumerate().map(((i, value)) => [
    #strong(str(value))
    #v(4pt)
    #rect(width: 100%, height: value * 1.65pt, fill: if i == 5 { jade } else { ink })
    #v(4pt)
    #months.at(i)
  ]))
#v(10pt)
#block(width: 100%, fill: pale, inset: 10pt)[June led the period with #sales.last() thousand in revenue.]
#pagebreak()
#title[Monthly detail]
#show table.cell.where(y: 0): strong
#table(columns: (1fr, 1fr, 1fr), align: (left, right, right), stroke: none,
  fill: (_, y) => if calc.even(y) { pale }, inset: 6pt,
  table.header([Month], [Sales (thousands)], [Running total]),
  ..sales.enumerate().map(((i, value)) => (months.at(i), str(value), str(sales.slice(0, i+1).sum()))).flatten())
#v(7pt)
Average monthly revenue: $mu = frac(#str(sales.sum()), #str(sales.len())) = #str(calc.round(sales.sum() / sales.len(), digits: 1))$ thousand.
