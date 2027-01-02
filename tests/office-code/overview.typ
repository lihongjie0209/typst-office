#let records = (
  (area: "East", city: "A", sales: 40, cost: 24),
  (area: "East", city: "A", sales: 60, cost: 30),
  (area: "West", city: "B", sales: 80, cost: 50),
  (area: "West", city: "C", sales: 20, cost: 10),
)
#excel.workbook(
  excel.sheet("Orders", widths: (16, 16, 14, 14),
    table: excel.table(name: "OrderData", data: records, columns: (
      (key: "area"), (key: "city"), (key: "sales"), (key: "cost"),
    )),
    images: (excel.image(read("mark.png", encoding: none),
      at: "F1", width: 48, alt: "Report mark"),),
    charts: (excel.chart("column", "B2:B5", (
      excel.series("Sales", "C2:C5", color: "#126686", data-labels: true),
      excel.series("Cost", "D2:D5", color: "#C85325", kind: "line", secondary: true),
    ), at: "F5", title: "Orders", legend: "bottom",
      x-title: "City", y-title: "Sales", y2-title: "Cost"),),
  ),
  excel.pivot("Summary", source: "OrderData", rows: ("area", "city"), values: (
    (field: "sales", title: "Revenue"),
    (field: "sales", aggregate: "average", title: "Mean"),
    (field: "cost", title: "Expenses"),
  )),
)
