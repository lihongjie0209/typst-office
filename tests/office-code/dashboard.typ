#import "theme.typ": primary, tint, banner
#import "data.typ": regions, total
#let header = (fill-color: primary, font-color: white, bold: true)
#let money = (number-format: "#,##0.00", fill-color: tint)
#let end = regions.len() + 3

#excel.workbook(excel.sheet(
  "经营指标", widths: (18, 18, 18, 18), heights: (32, 12, 22),
  excel.row(excel.cell("区域经营指标（万元）", colspan: 4, ..banner)),
  excel.row(),
  excel.row("区域", "销售收入", "成本", "毛利率"),
  ..regions.enumerate().map(((i, r)) => {
    let n = str(i + 4)
    excel.row(r.name, r.sales, r.cost,
      excel.formula("IF(B" + n + "=0,0,1-C" + n + "/B" + n + ")",
        result: if r.sales == 0 { 0 } else { 1 - r.cost / r.sales }))
  }),
  cells: (
    excel.at("A" + str(end + 1), "合计"),
    excel.at("B" + str(end + 1), excel.formula("SUM(B4:B" + str(end) + ")", result: total("sales"))),
    excel.at("C" + str(end + 1), excel.formula("SUM(C4:C" + str(end) + ")", result: total("cost"))),
  ),
  styles: (
    excel.style("A3:D3", header),
    excel.style("B4:C" + str(end), money),
    excel.style("D4:D" + str(end), (number-format: "0.0%",)),
    excel.style("A" + str(end + 1) + ":D" + str(end + 1), header),
  ),
  charts: (excel.chart("column", "A4:A" + str(end), (
    excel.series("销售收入", "B4:B" + str(end)),
    excel.series("毛利率", "D4:D" + str(end), kind: "line", secondary: true),
  ), at: "A" + str(end + 3), title: "销售收入与毛利率"),),
))
