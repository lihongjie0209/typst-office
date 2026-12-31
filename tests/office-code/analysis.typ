#import "theme.typ": primary, tint
#let orders = (
  (region: "华东", item: "设备", amount: 120),
  (region: "华南", item: "服务", amount: 150),
  (region: "华东", item: "服务", amount: 60),
)
#let summary(name, op) = excel.pivot(
  name, source: "Orders", rows: "区域", values: "金额", aggregate: op,
)
#excel.workbook(
  excel.sheet("订单", widths: (18, 18, 18),
    table: excel.table(
      name: "Orders", data: orders,
      columns: (
        (key: "region", title: "区域"),
        (key: "item", title: "品类"),
        (key: "amount", title: "金额"),
      ),
    ),
  ),
  summary("区域销售额", "sum"),
  summary("订单均价", "average"),
  summary("订单量", "count"),
  excel.sheet("目标试算", widths: (20, 20, 20), protect: true,
    styles: (excel.style("A1:C1", (bold: true, font-color: white, fill-color: primary)),),
    excel.row("目标", "实际", "完成率"),
    excel.row(
      excel.cell(400, locked: false, fill-color: tint),
      excel.cell(330, locked: false, fill-color: tint),
      excel.formula("IF(A2=0,0,B2/A2)", result: 0.825,
                    number-format: "0.0%", hidden-formula: true),
    ),
  ),
)
