// The first sheet is an editable form. The second hides intermediate values.
#excel.workbook(
  excel.sheet(
    "Rules",
    widths: (18, 18),
    validations: (
      excel.validation("A2:A4", choices: ("是", "否")),
      excel.validation("B2:B4", min: 0, max: 100, integer: true),
    ),
    conditions: (
      excel.condition("B2:B4", ">=", 80, fill-color: "#00FF00"),
    ),
    excel.row("已审核", "得分"),
    excel.row("是", 80),
    excel.row("否", 55),
    excel.row("是", 98),
  ),
  excel.sheet(
    "Layout",
    widths: (20, 16, 20),
    heights: (24, 18),
    hidden-rows: (3,),
    hidden-columns: (2,),
    excel.row(
      excel.cell("指标", border: "thin", border-color: "#184966",
                 font-name: "Arial", font-size: 14, valign: "center"),
      "基数", "结果",
    ),
    excel.row(
      "得分率", 300,
      excel.formula("B3/B2", result: 233 / 300, number-format: "0.00%",
                    border: (top: "double", bottom: "thin"), border-color: "#AE3840",
                    font-name: "Arial", font-size: 12, valign: "center"),
    ),
    excel.row("总分", excel.formula("SUM(Rules!B2:B4)", result: 233)),
  ),
)
