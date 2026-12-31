#import "components.typ": by-region, print-report
#let sales = (
  (area: "华东", kind: "设备", amount: 120, cost: 72),
  (area: "华南", kind: "服务", amount: 150, cost: 80),
  (area: "华东", kind: "服务", amount: 60, cost: 36),
  (area: "华南", kind: "设备", amount: 90, cost: 54),
)
#excel.workbook(
  excel.sheet("销售明细", widths: (20, 20, 18, 18),
    print: print-report("A1:D5", breaks: (3,)),
    table: excel.table(name: "Sales", data: sales, columns: (
      (key: "area", title: "区域"), (key: "kind", title: "品类"),
      (key: "amount", title: "金额"), (key: "cost", title: "成本"),
    )),
  ),
  by-region("区域分析", "Sales"),
)
