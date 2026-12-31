#set page(paper: "a4", margin: 25mm)
#set text(lang: "zh", size: 12pt)
= 项目核对
本季度的预算见 @budget，核对流程见 @steps。

#figure(
  table(
    columns: (130pt, 104pt, 104pt),
    rows: (32pt, 30pt, 30pt),
    inset: (x: 9pt, y: 4pt),
    fill: (_, y) => if y == 0 { rgb("#e4f2f0") },
    table.header([*区域*], [*收入*], [*成本*]),
    table.cell(breakable: false)[华东], [120], [72],
    table.cell(breakable: false)[华南], [150], [80],
  ),
  caption: [区域预算（万元）],
) <budget>

#figure([登记订单 → 核对金额 → 复核汇总], caption: [核对流程]) <steps>

请按 @steps 核对 @budget 中的各项金额。
