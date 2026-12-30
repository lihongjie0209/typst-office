#set text(lang: "zh", size: 11pt)
#set page(paper: "a4", margin: 25mm,
  header: [项目报告 · 归档版], numbering: "1 / 1")
#set heading(numbering: "1.1")

#outline()

= 项目概况 <intro>
本报告涵盖两笔支出。#footnote[金额单位为人民币。#link("https://example.org/?a=1&b=2")[原始记录]]

#table(
  columns: (110pt, 70pt),
  fill: (_, y) => if y == 0 { rgb("#c2e0ed") },
  table.header([*项目*], [*金额*]),
  [印刷], [350.00],
  [装订], [140.00],
)

#pagebreak()
= 审核记录 <audit>
详见 @intro。#footnote[两项支出均已复核。]

#link(<intro>)[返回项目概况]
