#excel.workbook(
  excel.sheet(
    "Dates & values",
    freeze-rows: 1, freeze-columns: 1, widths: (26, 24, 20, 20, 20, 22),
    excel.row("Text", "Number", "Flag", "Blank", "Date", "Date and time"),
    excel.row(
      "00123", 123, true, none,
      datetime(year: 2024, month: 2, day: 29),
      datetime(year: 2024, month: 2, day: 29, hour: 12, minute: 0, second: 0),
    ),
    excel.row("中文 & <xml>", -3.25, false, "", "  padded  ", "A\nB"),
    excel.row("=1+2", "+1", "-2", "@example", "=SUM(B2:B3)", "00001111222233334444"),
    excel.row(excel.formula("=B2+B3"), excel.formula("=0", result: 0)),
  ),
  excel.sheet(
    "Merges", widths: (16, 16, 16),
    excel.row(
      excel.cell("Title", colspan: 2, rowspan: 2, italic: true, underline: true,
                 wrap: true, align: "center"),
      "Right",
    ),
    excel.row("Below"),
    excel.row("Left", "Middle", "End"),
  ),
)
