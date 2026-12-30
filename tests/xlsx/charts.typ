#excel.workbook(
  excel.sheet(
    "Sales Data",
    widths: (16, 14),
    charts: (
      excel.chart("column", "A2:A4", "B2:B4", at: "E2", title: "Sales by region"),
      excel.chart("bar", "A2:A4", "B2:B4", at: "N2", title: "Regional totals"),
      excel.chart("line", "A2:A4", "B2:B4", at: "E20", title: "Sales comparison"),
      excel.chart("pie", "A2:A4", "B2:B4", at: "N20", title: "Sales share"),
    ),
    excel.row("Region", "Sales"),
    excel.row("East", 4260),
    excel.row("South", 3360),
    excel.row("North", 4200),
  ),
)
