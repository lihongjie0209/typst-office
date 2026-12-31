#let record(area, city, year, category, amount) = (
  Area: area, City: city, Year: year, Category: category, Amount: amount,
)
#excel.workbook(
  excel.sheet("Data", table: excel.table(name: "Orders",
    data: (
      record("East", "A", "Y1", "Service", 4),
      record("East", "B", "Y2", "Goods", 10),
      record("South", "C", "Y1", "Goods", 30),
      record("South", "A", "Y2", "Service", 11),
      record("South", "A", "Y1", "Goods", 20),
    ),
    columns: ((key: "Area"), (key: "City"), (key: "Year"),
              (key: "Category"), (key: "Amount")),
  )),
  excel.pivot("Summary", source: "Orders", rows: ("Area", "City"),
              columns: ("Year", "Category"), values: "Amount"),
  excel.sheet("About",
    excel.row(excel.cell("Typst", link: "https://typst.app/",
                         note: "Refresh the pivot after editing Data.")),
  ),
)
