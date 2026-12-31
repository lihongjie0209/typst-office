// One dataset drives both the native Excel table and the editable chart.
#let records = (
  (region: "East", amount: 12, cost: 7),
  (region: "West", amount: 15, cost: 8),
)

#excel.workbook(
  excel.sheet(
    "Sales",
    widths: (18, 16, 16),
    table: excel.table(
      name: "SalesData",
      data: records,
      columns: (
        (key: "region", title: "区域"),
        (key: "amount", title: "金额", format: "0.00", total: "sum"),
        (key: "cost", title: "成本"),
      ),
    ),
    charts: (
      excel.chart("column", "A2:A3", (
        excel.series("收入", "B2:B3"),
        excel.series("成本", "C2:C3"),
      ), at: "E2", title: "对比"),
      excel.chart("pie", "A2:A3", (
        excel.series("收入", "B2:B3"),
      ), at: "E20", title: "收入占比"),
    ),
  ),
)
