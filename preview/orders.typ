// Edit one input, e.g. 25, to recalculate the range and its cross-sheet dependent.
#excel.workbook(
  excel.sheet("Orders",
    excel.row("Product", "Units", "Price", "Revenue"),
    excel.row("Apple", 25, 2, excel.formula("B2*C2")),
    excel.row("Orange", 10, 3, excel.formula("B3*C3")),
    excel.row("Total", excel.formula("SUM(B2:B3)"), "", excel.formula("SUM(D2:D3)")),
  ),
  excel.sheet("Summary",
    excel.row("Revenue", excel.formula("Orders!D4")),
  ),
)
