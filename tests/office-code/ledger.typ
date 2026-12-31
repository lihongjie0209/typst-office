#import "theme.typ": banner
#import "data.typ": regions
#let block(name, at, key, title) = excel.table(
  name: name, at: at, data: regions,
  columns: (
    (key: "name", title: "区域"),
    (key: key, title: title, format: "#,##0.00", total: "sum"),
  ),
)
#excel.workbook(
  excel.sheet(
    "季度核对", widths: (18, 20, 4, 18, 20), heights: (32,),
    excel.row(excel.cell("区域经营明细（万元）", colspan: 5, ..banner)),
    tables: (
      block("Revenue", "A3", "sales", "销售收入"),
      block("Costs", "D3", "cost", "成本"),
    ),
    print: excel.print(
      paper: "a4", orientation: "landscape", repeat-rows: "1:3",
      area: "A1:E" + str(regions.len() + 4), fit-width: 1, fit-height: 0,
    ),
  ),
)
