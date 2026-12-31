#import "components.typ": memo, sign-off
#import "data.typ": regions, total
#import "theme.typ": primary, tint
#show: memo.with([季度经营数据复核单])

#let mark = image("mark.png", width: 42pt, alt: "Quarterly report")
#context if target() == "docx" {
  docx.float(x: 398pt, y: -32pt, wrap: "square", mark)
} else {
  place(right + top, dy: -23pt, mark)
  v(28pt)
}

#docx.par(keep-lines: true)[
  本期纳入复核的区域为 #regions.map(r => r.name).join("、")。
  销售收入合计 #total("sales") 万元，成本合计 #total("cost") 万元。
  请逐项确认原始凭证、收入确认日期和成本归属月份。
]

#docx.par(keep-next: true, before: 18pt)[#text(fill: primary, weight: "bold")[区域明细（万元）]]

#table(
  columns: (110pt, 110pt, 110pt, 110pt),
  inset: (x: 8pt, y: 7pt),
  stroke: 0.5pt + rgb("#abc7c9"),
  fill: (_, y) => if y == 0 or y == regions.len() + 1 { tint },
  table.header([*区域*], [*销售收入*], [*成本*], [*毛利*]),
  ..regions.map(r => ([#r.name], [#r.sales], [#r.cost], [#(r.sales - r.cost)])).flatten(),
  [*合计*], [#total("sales")], [#total("cost")], [#(total("sales") - total("cost"))],
)

#docx.par(keep-next: true, before: 18pt)[#text(fill: primary, weight: "bold")[复核要求]]

复核人应确认收入与成本的统计范围一致。发现差异时，请列出订单编号、差异金额和处理意见，完成更正后再提交审批。

#sign-off(("经办人", "复核人", "负责人"))
