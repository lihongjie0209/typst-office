#import "theme.typ": report, tint
#import "data.typ": regions, total
#show: report

= 经营概况
本季度销售收入为 #total("sales") 万元，成本为 #total("cost") 万元。

各区域合计毛利为 #(total("sales") - total("cost")) 万元。下表按区域列示收入和成本，金额单位为万元。

#[
  #set par(first-line-indent: 0pt, justify: false)
  #table(
    columns: (120pt, 108pt, 108pt),
    fill: (_, y) => if y == 0 { tint },
    table.header([*区域*], [*销售收入*], [*成本*]),
    ..regions.map(r => ([#r.name], [#r.sales], [#r.cost])).flatten(),
  )
]

= 核对说明
销售收入和成本分别汇总。请在工作簿中核对各区域原始数据。
