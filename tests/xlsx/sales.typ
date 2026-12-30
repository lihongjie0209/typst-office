// Editable formulas retain both the expression and a precomputed display value.
#let sales = (
  ("华东", 120, 35.5),
  ("华南", 80, 42.0),
  ("华北", 150, 28.0),
)
#let header(..labels) = excel.row(..labels.pos().map(
  label => excel.cell(label, bold: true, font-color: "#FFFFFF", fill-color: rgb("#184966"))
))
#let money = "#,##0.00"
#let rows = sales.enumerate().map(((i, item)) => {
  let (region, qty, price) = item
  let n = str(i + 2)
  excel.row(
    region, qty,
    excel.cell(price, number-format: money),
    excel.formula("B" + n + "*C" + n, result: qty * price, number-format: money),
  )
})

#excel.workbook(
  excel.sheet(
    "销售明细",
    freeze-rows: 1, auto-filter: true, widths: (18, 12, 16, 18),
    header("区域", "数量", "单价", "金额"),
    ..rows,
  ),
  excel.sheet(
    "汇总",
    freeze-rows: 1, widths: (18, 18),
    header("指标", "结果"),
    excel.row("销售总额", excel.formula(
      "SUM('销售明细'!D2:D" + str(sales.len() + 1) + ")",
      result: sales.map(item => item.at(1) * item.at(2)).sum(),
      bold: true, number-format: money,
    )),
  ),
)
