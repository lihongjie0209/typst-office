#let plot(kind, anchor, title) = excel.chart(kind, "A2:A5", (
  excel.series("收入", "B2:B5"), excel.series("成本", "C2:C5"),
), at: anchor, title: title)
#excel.workbook(excel.sheet("图表", widths: (12, 14, 14),
  excel.row("月份", "收入", "成本"),
  excel.row(1, 12, 10), excel.row(2, 16, 9),
  excel.row(3, 18, 14), excel.row(4, 17, 11),
  charts: (
    plot("area", "E2", "面积图"), plot("stacked-column", "N2", "堆积柱形图"),
    plot("stacked-bar", "E20", "堆积条形图"), plot("doughnut", "N20", "圆环图"),
    plot("radar", "E38", "雷达图"), plot("scatter", "N38", "散点图"),
  ),
))
