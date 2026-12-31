// The reference supplies Word styles. Only the content below enters the report.
#docx.template("reference.docx")
#set text(lang: "zh")
#set heading(numbering: "1.1")
#set page(paper: "a4", margin: 25mm, numbering: "1 / 1")

= 销售回顾 <results>

#docx.style("重点提示")[本期销售额为 27 万元，成本为 15 万元。]

销售额来自华东和华西两个区域。分区数据见 @detail。

== 区域明细 <detail>

#table(
  columns: (110pt, 110pt, 110pt),
  table.header([*区域*], [*销售额（万元）*], [*成本（万元）*]),
  [华东], [12], [7],
  [华西], [15], [8],
)
