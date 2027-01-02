"""Run with python3 tests/xlsx/run.py target/debug/typst after building the CLI."""

from base64 import b64decode
from datetime import date
import hashlib
import io
import json
import os
from pathlib import Path
import posixpath
import subprocess
import sys
import tempfile
import unittest
import xml.etree.ElementTree as ET
import zipfile


HERE = Path(__file__).resolve().parent
SALES = HERE / "sales.typ"
X = "{http://schemas.openxmlformats.org/spreadsheetml/2006/main}"
R = "{http://schemas.openxmlformats.org/officeDocument/2006/relationships}"
SIMPLE = '#excel.workbook(excel.sheet("Test", excel.row("a", 2)))'
PNG = b64decode(
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABAQAAAAA3bvkkAAAACklEQVQI12NoAAAAggCB3UNq9AAA"
    "AABJRU5ErkJggg=="
)
TABLE_FUNCTION = """#let report(name, anchor) = excel.table(
  name: name, at: anchor, data: ((region: "West", amount: 12),),
  columns: ((key: "region"), (key: "amount", title: "Revenue", total: "sum")),
)
"""
COMBO = """#excel.workbook(excel.sheet("Sales",
  excel.row("Region", "Amount", "Cost"),
  excel.row("East", 40, 15),
  excel.row("West", 30, 10),
  charts: (excel.chart("column", "A2:A3", (
    excel.series("Amount", "B2:B3"),
    excel.series("Cost", "C2:C3", kind: "line", secondary: true),
  ), at: "E2"),),
))"""
PIVOT = """#excel.workbook(
  excel.sheet("Sales", table: excel.table(name: "SalesData",
    data: ((area: "West", sales: 10), (area: "East", sales: 30), (area: "West", sales: 20)),
    columns: ((key: "area", title: "Region"), (key: "sales", title: "Amount")),
  )),
  excel.pivot("Summary", source: "SalesData", rows: "Region", values: "Amount", aggregate: "sum"),
)"""
MULTI_PIVOT = """#excel.workbook(
  excel.sheet("Sales", table: excel.table(name: "SalesData",
    data: (
      (area: "West", sales: 10, price: 6, category: "Retail"),
      (area: "East", sales: 30, price: 4, category: "Retail"),
      (area: "West", sales: 20, price: 2, category: "Wholesale"),
    ),
    columns: ((key: "area", title: "Region"), (key: "sales", title: "Amount"),
              (key: "price", title: "Price"), (key: "category", title: "Category")),
  )),
  excel.pivot("Summary", source: "SalesData", rows: "Region", filter: "Category",
    values: (
      "Amount",
      (field: "Amount", aggregate: "average", title: "Mean"),
      (field: "Price", aggregate: "min", title: "Lowest"),
      (field: "Price", aggregate: "max", title: "Highest"),
    ),
  ),
)"""
MATRIX_PIVOT = """#let record(region, product, quarter, channel, amount) = (
  region: region, product: product, quarter: quarter, channel: channel, amount: amount, rep: "Li",
)
#excel.workbook(
  excel.sheet("Sales", table: excel.table(name: "SalesData",
    data: (
      record("West", "A", "Q1", "Web", 10),
      record("West", "A", "Q1", "Web", 20),
      record("West", "A", "Q2", "Web", 30),
      record("West", "B", "Q1", "Web", 40),
      record("East", "B", "Q1", "Store", 50),
    ),
    columns: ((key: "region"), (key: "product"), (key: "quarter"),
              (key: "channel"), (key: "amount"), (key: "rep")),
  )),
  excel.pivot("Summary", source: "SalesData", filter: "rep",
    rows: ("region", "product"), columns: ("quarter", "channel"),
    values: "amount", aggregate: "average",
  ),
)"""


def cli(*args, source=None, error=None, cwd=None):
    env = os.environ.copy()
    env.pop("TYPST_FEATURES", None)
    p = subprocess.run(
        [BINARY, *args], capture_output=True, env=env, timeout=60, cwd=cwd,
        input=source.encode() if source is not None else None,
    )
    stderr = p.stderr.decode(errors="replace")
    if error is None:
        if p.returncode != 0:
            raise AssertionError(stderr)
    elif (p.returncode <= 0 or p.stdout or "error:" not in stderr
          or error.lower() not in stderr.lower() or "panicked" in stderr):
        raise AssertionError(f"expected failure containing {error!r}, got {p!r}")
    if (dest := os.getenv("TYPST_OFFICE_CASES")) and p.stdout.startswith(b"PK"):
        name = hashlib.sha256(p.stdout).hexdigest()[:16] + ".xlsx"
        (Path(dest) / name).write_bytes(p.stdout)
    return p.stdout


class Package:
    def __init__(self, data):
        with zipfile.ZipFile(io.BytesIO(data)) as z:
            self.names = z.namelist()
            if z.testzip() or len(set(self.names)) != len(self.names):
                raise AssertionError("invalid ZIP or duplicate part")
            self.parts = {
                n: ET.fromstring(z.read(n)) for n in self.names
                if n.endswith((".xml", ".rels"))
            }
        self.book = self.parts["xl/workbook.xml"]
        self.styles = self.parts["xl/styles.xml"]
        rels = self.parts["xl/_rels/workbook.xml.rels"]
        targets = {r.get("Id"): r.get("Target") for r in rels}
        self.sheets = {
            s.get("name"): self.parts["xl/" + targets[s.get(R + "id")]]
            for s in self.book.iter(X + "sheet")
        }
        strings = self.parts.get("xl/sharedStrings.xml", [])
        self.strings = ["".join(s.itertext()) for s in strings]

    def related(self, path, link, kind, attr="id"):
        base, name = posixpath.split(path)
        rels = self.parts[f"{base}/_rels/{name}.rels"]
        rel, = [r for r in rels if r.get("Id") == link.attrib[R + attr]]
        if not rel.attrib["Type"].endswith("/" + kind) or rel.get("TargetMode") == "External":
            raise AssertionError(f"invalid {kind} relationship for {path}")
        return posixpath.normpath(posixpath.join(base, rel.attrib["Target"])).lstrip("/")

    def cells(self, name):
        return {c.get("r"): c for c in self.sheets[name].iter(X + "c")}

    def string(self, cell):
        if cell.get("t") == "inlineStr":
            return "".join(cell.find(X + "is").itertext())
        if cell.get("t") != "s":
            raise AssertionError(f"expected text at {cell.get('r')}")
        return self.strings[int(cell.findtext(X + "v"))]

    def style(self, cell):
        return self.styles.find(X + "cellXfs")[int(cell.get("s", "0"))]


class XlsxTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.sales = Package(cli("compile", "--format", "xlsx", SALES, "-"))
        cls.types = Package(cli("compile", "-f", "xlsx", HERE / "types.typ", "-"))
        cls.enterprise = Package(cli("compile", "-f", "xlsx", HERE / "enterprise.typ", "-"))
        cls.rules = Package(cli("compile", "-f", "xlsx", HERE / "rules.typ", "-"))

    def reject(self, source, error="error:"):
        cli("compile", "-f", "xlsx", "-", "-", source=source, error=error)

    def test_extension_and_inferred_path(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "销售.XLSX"
            cli("compile", SALES, path)
            self.assertEqual(list(Package(path.read_bytes()).sheets), ["销售明细", "汇总"])
            (Path(tmp) / "main.typ").write_text(SIMPLE, encoding="utf8")
            cli("compile", "--format", "xlsx", "main.typ", cwd=tmp)
            self.assertTrue((Path(tmp) / "main.xlsx").exists())

    def test_stdin_stdout(self):
        data = cli("compile", "-f", "xlsx", "-", "-", source=SIMPLE)
        self.assertTrue(data.startswith(b"PK"))
        self.assertEqual(list(Package(data).sheets), ["Test"])

    def test_target(self):
        result = cli("eval", "--target", "xlsx", "--format", "json", "target()")
        self.assertEqual(json.loads(result), "xlsx")

    def test_page_selection(self):
        cli("compile", "-f", "xlsx", "--pages", "1", SALES, "-", error="--pages")

    def test_package(self):
        book = self.sales
        self.assertEqual(list(book.sheets), ["销售明细", "汇总"])
        types = {t.get("PartName"): t.get("ContentType")
                 for t in book.parts["[Content_Types].xml"]}
        self.assertEqual(types["/xl/workbook.xml"],
                         "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml")
        for part, xml in book.parts.items():
            if part.endswith(".rels"):
                self.assertEqual(len(xml), len({r.get("Id") for r in xml}))
                for r in xml:
                    self.assertNotEqual(r.get("TargetMode"), "External")
                    path = posixpath.join(posixpath.dirname(posixpath.dirname(part)),
                                          r.get("Target"))
                    self.assertIn(posixpath.normpath(path).lstrip("/"), book.names)

    def test_calculation(self):
        book = self.sales
        cells = book.cells("销售明细")
        for i, (region, amount) in enumerate([("华东", 4260), ("华南", 3360), ("华北", 4200)], 2):
            self.assertEqual(book.string(cells[f"A{i}"]), region)
            formula = cells[f"D{i}"]
            self.assertEqual(formula.findtext(X + "f"), f"B{i}*C{i}")
            self.assertEqual(float(formula.findtext(X + "v")), amount)
        total = book.cells("汇总")["B2"]
        self.assertEqual(total.findtext(X + "f"), "SUM('销售明细'!D2:D4)")
        self.assertEqual(float(total.findtext(X + "v")), 11820)
        self.assertEqual(book.book.find(X + "calcPr").get("fullCalcOnLoad"), "1")

    def test_formula_cache(self):
        cells = self.types.cells("Dates & values")
        self.assertEqual(cells["A5"].findtext(X + "f"), "B2+B3")
        self.assertFalse(cells["A5"].findtext(X + "v"))
        self.assertEqual(float(cells["B5"].findtext(X + "v")), 0)

    def test_styles(self):
        book = self.sales
        cells = book.cells("销售明细")
        xf = book.style(cells["A1"])
        font = book.styles.find(X + "fonts")[int(xf.get("fontId"))]
        fill = book.styles.find(X + "fills")[int(xf.get("fillId"))]
        self.assertIsNotNone(font.find(X + "b"))
        self.assertEqual(font.find(X + "color").get("rgb"), "FFFFFFFF")
        self.assertEqual(fill.find(f".//{X}fgColor").get("rgb"), "FF184966")
        formats = {fmt.get("numFmtId"): fmt.get("formatCode")
                   for fmt in book.styles.find(X + "numFmts")}
        self.assertEqual(formats[book.style(cells["D2"]).get("numFmtId")], "#,##0.00")

    def test_layout(self):
        sheet = self.sales.sheets["销售明细"]
        self.assertEqual(sheet.find(X + "autoFilter").get("ref"), "A1:D4")
        self.assertTrue(all(float(c.get("width")) >= 12 for c in sheet.find(X + "cols")))
        pane = self.types.sheets["Dates & values"].find(f".//{X}pane")
        self.assertEqual(pane.get("state"), "frozen")
        self.assertEqual(pane.get("topLeftCell"), "B2")

    def test_merge_placement(self):
        book = self.types
        merged = book.sheets["Merges"].find(f".//{X}mergeCell")
        self.assertEqual(merged.get("ref"), "A1:B2")
        cells = book.cells("Merges")
        for ref, value in [("A1", "Title"), ("C1", "Right"), ("C2", "Below"), ("A3", "Left")]:
            self.assertEqual(book.string(cells[ref]), value)
        style = book.style(cells["A1"])
        align = style.find(X + "alignment")
        self.assertEqual(align.get("horizontal"), "center")
        self.assertEqual(align.get("wrapText"), "1")
        font = book.styles.find(X + "fonts")[int(style.get("fontId"))]
        self.assertIsNotNone(font.find(X + "i"))
        self.assertIsNotNone(font.find(X + "u"))

    def test_native_types(self):
        cells = self.types.cells("Dates & values")
        self.assertEqual(self.types.string(cells["A2"]), "00123")
        self.assertEqual(cells["B2"].get("t", "n"), "n")
        self.assertEqual(float(cells["B3"].findtext(X + "v")), -3.25)
        for ref, flag in [("C2", "1"), ("C3", "0")]:
            self.assertEqual(cells[ref].get("t"), "b")
            self.assertEqual(cells[ref].findtext(X + "v"), flag)
        if "D2" in cells:
            self.assertIsNone(cells["D2"].find(X + "v"))
        serial = (date(2024, 2, 29) - date(1899, 12, 30)).days
        for ref, value in [("E2", serial), ("F2", serial + 0.5)]:
            self.assertAlmostEqual(float(cells[ref].findtext(X + "v")), value)
            self.assertNotEqual(self.types.style(cells[ref]).get("numFmtId"), "0")

    def test_literal_text(self):
        cells = self.types.cells("Dates & values")
        for ref, text in [("A3", "中文 & <xml>"), ("E3", "  padded  "), ("F3", "A\nB"),
                          ("A4", "=1+2"), ("B4", "+1"), ("C4", "-2"), ("D4", "@example"),
                          ("E4", "=SUM(B2:B3)"), ("F4", "00001111222233334444")]:
            self.assertEqual(self.types.string(cells[ref]), text)
            self.assertIsNone(cells[ref].find(X + "f"))

    def test_explicit_cell_links_and_notes(self):
        src = """#excel.workbook(excel.sheet("Contact", protect: true,
  excel.row(excel.cell("Visit", link: "https://example.org/?x=1&y=2",
                       note: "A & B", bold: true, locked: false),
            excel.cell("Mail", link: "mailto:team@example.org"),
            "https://example.org/"),
  excel.row(3, excel.formula("A2+1", result: 4, note: "Computed")),
))"""
        book = Package(cli("compile", "--office-strict", "-f", "xlsx", "-", "-", source=src))
        sheet = book.sheets["Contact"]
        cells = book.cells("Contact")
        self.assertEqual(book.string(cells["A1"]), "Visit")
        self.assertEqual(book.string(cells["C1"]), "https://example.org/")
        self.assertEqual(cells["B2"].findtext(X + "f"), "A2+1")
        xf = book.style(cells["A1"])
        self.assertEqual(xf.find(X + "protection").get("locked"), "0")
        self.assertIsNotNone(book.styles.find(X + "fonts")[int(xf.get("fontId"))].find(X + "b"))
        rels = book.parts["xl/worksheets/_rels/sheet1.xml.rels"]
        links = {}
        for link in sheet.iter(X + "hyperlink"):
            rel, = [r for r in rels if r.get("Id") == link.get(R + "id")]
            self.assertTrue(rel.get("Type").endswith("/hyperlink"))
            self.assertEqual(rel.get("TargetMode"), "External")
            links[link.get("ref")] = rel.get("Target")
        self.assertEqual(links, {"A1": "https://example.org/?x=1&y=2", "B1": "mailto:team@example.org"})
        comments, = [r for r in rels if r.get("Type").endswith("/comments")]
        path = posixpath.normpath(posixpath.join("xl/worksheets", comments.get("Target")))
        notes = {n.get("ref"): "".join(t.text or "" for t in n.iter(X + "t"))
                 for n in book.parts[path.lstrip("/")].iter(X + "comment")}
        self.assertEqual(notes, {"A1": "A & B", "B2": "Computed"})
        vml = book.related("xl/worksheets/sheet1.xml", sheet.find(X + "legacyDrawing"), "vmlDrawing")
        self.assertIn(vml, book.names)

    def test_invalid_cell_links_and_notes(self):
        for args in ['"X", link: "file:///tmp/test"', '"X", link: "javascript:void(0)"',
                     '"X", link: "https://a:b@example.org"', '"X", link: "https://"', '"X", link: "https://a b"',
                     '1, link: "https://example.org/"', '"", link: "https://example.org/"',
                     '"X", note: ""', '"X", note: "A" * 32714']:
            with self.subTest(args=args):
                self.reject(f'#excel.workbook(excel.sheet("T", excel.row(excel.cell({args}))))')
        for prop in ['note: "Text"', 'link: "https://example.org/"']:
            with self.subTest(prop=prop):
                self.reject(f'#excel.workbook(excel.sheet("T", styles: (excel.style("A1", ({prop},)),)))')

    def test_embedded_png_and_jpeg_share_drawing_with_chart(self):
        jpeg = b64decode(
            "/9j/4AAQSkZJRgABAQAAAAAAAAD/2wBDAAMCAgICAgMCAgIDAwMDBAYEBAQEBAgGBgUGCQgKCgkI"
            "CQkKDA8MCgsOCwkJDRENDg8QEBEQCgwSExIQEw8QEBD/wAALCAABAAEBAREA/8QAFAABAAAAAAAA"
            "AAAAAAAAAAAACf/EABQQAQAAAAAAAAAAAAAAAAAAAAD/2gAIAQEAAD8AVN//2Q=="
        )
        src = COMBO.replace("charts:", f"""images: (
    excel.image(bytes({tuple(PNG)}), at: "B2", width: 120, height: 80, alt: "A & B"),
    excel.image(bytes({tuple(jpeg)})),
  ), charts:""")
        data = cli("compile", "--office-strict", "-f", "xlsx", "-", "-", source=src)
        book = Package(data)
        drawing, = book.sheets["Sales"].iter(X + "drawing")
        path = book.related("xl/worksheets/sheet1.xml", drawing, "drawing")
        xdr = "{http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing}"
        a = "{http://schemas.openxmlformats.org/drawingml/2006/main}"
        chart, = book.parts[path].iter("{http://schemas.openxmlformats.org/drawingml/2006/chart}chart")
        self.assertIn(book.related(path, chart, "chart"), book.parts)
        found = {}
        with zipfile.ZipFile(io.BytesIO(data)) as archive:
            for anchor in book.parts[path]:
                pic = anchor.find(xdr + "pic")
                if pic is None:
                    continue
                origin = anchor.find(xdr + "from")
                pos = tuple(int(origin.findtext(xdr + axis)) for axis in ("col", "row"))
                blip = pic.find(f"{xdr}blipFill/{a}blip")
                target = book.related(path, blip, "image", attr="embed")
                alt = pic.find(f"{xdr}nvPicPr/{xdr}cNvPr").get("descr", "")
                found[pos] = archive.read(target), alt
                if pos == (1, 1):
                    extent = pic.find(f"{xdr}spPr/{a}xfrm/{a}ext")
                    self.assertEqual(int(extent.get("cx")), 120 * 9525)
                    self.assertEqual(int(extent.get("cy")), 80 * 9525)
        self.assertEqual(found, {(0, 0): (jpeg, ""), (1, 1): (PNG, "A & B")})

    def test_single_dimension_preserves_image_aspect_ratio(self):
        src = f"""#let logo = bytes({tuple(PNG)})
#excel.workbook(excel.sheet("T", images: (
  excel.image(logo, width: 31),
  excel.image(logo, height: 47, at: "B2"),
)))"""
        book = Package(cli("compile", "-f", "xlsx", "-", "-", source=src))
        drawing = book.parts["xl/drawings/drawing1.xml"]
        extents = drawing.findall(".//{*}pic/{*}spPr/{*}xfrm/{*}ext")
        self.assertCountEqual([(int(e.get("cx")), int(e.get("cy"))) for e in extents],
                              [(31 * 9525, 31 * 9525), (47 * 9525, 47 * 9525)])

    def test_invalid_worksheet_images(self):
        for args in ['at: "A0"', 'at: "XFE1"', 'at: "B2:C3"', 'width: 0', 'height: -1',
                     'width: 2.5', 'width: 16385', 'at: "XFD1", width: 120',
                     'at: "A1048576", height: 80', 'alt: "A" * 256']:
            with self.subTest(args=args):
                self.reject(f'#excel.workbook(excel.sheet("T", images: ('
                            f'excel.image(bytes({tuple(PNG)}), {args}),)))')
        self.reject('#excel.workbook(excel.sheet("T", images: (excel.image(bytes("bad")),)))')
        self.reject(f"""#let logo = bytes({tuple(PNG)})
#excel.workbook(excel.sheet("T", images: (excel.image(logo), excel.image(logo, at: "$A$1"))))""",
                    "duplicate image anchor")

    def test_native_chart_types_anchors_and_series(self):
        book = Package(cli("compile", "-f", "xlsx", HERE / "charts.typ", "-"))
        chart = "{http://schemas.openxmlformats.org/drawingml/2006/chart}"
        drawing = "{http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing}"
        main = "{http://schemas.openxmlformats.org/drawingml/2006/main}"

        sheet = book.sheets["Sales Data"]
        link, = sheet.iter(X + "drawing")
        path = book.related("xl/worksheets/sheet1.xml", link, "drawing")
        expected = {
            (4, 1): ("barChart", "col", "Sales by region"),
            (13, 1): ("barChart", "bar", "Regional totals"),
            (4, 19): ("lineChart", None, "Sales comparison"),
            (13, 19): ("pieChart", None, "Sales share"),
        }
        for anchor in book.parts[path]:
            origin = anchor.find(drawing + "from")
            pos = tuple(int(origin.findtext(drawing + a)) for a in ("col", "row"))
            self.assertIn(pos, expected)
            kind, direction, title = expected.pop(pos)
            link, = anchor.iter(chart + "chart")
            part = book.parts[book.related(path, link, "chart")]
            label = part.find(f"{chart}chart/{chart}title")
            self.assertEqual("".join(t.text for t in label.iter(main + "t")), title)
            shape = part.find(f".//{chart}plotArea/{chart}{kind}")
            self.assertIsNotNone(shape, title)
            if direction:
                self.assertEqual(shape.find(chart + "barDir").attrib["val"], direction)
            series, = shape.iter(chart + "ser")
            categories = series.find(chart + "cat")
            values = series.find(chart + "val")
            self.assertEqual(categories.findtext(f".//{chart}f"), "'Sales Data'!$A$2:$A$4")
            self.assertEqual(values.findtext(f".//{chart}f"), "'Sales Data'!$B$2:$B$4")
            self.assertEqual([v.text for v in categories.iter(chart + "v")],
                             ["East", "South", "North"])
            self.assertEqual([float(v.text) for v in values.iter(chart + "v")],
                             [4260, 3360, 4200])
        self.assertFalse(expected, "missing charts")

    def test_extra_native_chart_kinds(self):
        src = """#let plot(kind, anchor) = excel.chart(kind, "A2:A3", (
  excel.series("Units", "B2:B3"), excel.series("Price", "C2:C3"),
), at: anchor)
#excel.workbook(excel.sheet("Sales",
  excel.row("Day", "Units", "Price"),
  excel.row(1, 12, 10),
  excel.row(2, 16, 9),
  charts: (plot("area", "E2"), plot("stacked-column", "N2"),
           plot("stacked-bar", "E20"), plot("doughnut", "N20"),
           plot("radar", "E38"), plot("scatter", "N38")),
))"""
        c = "{http://schemas.openxmlformats.org/drawingml/2006/chart}"
        book = Package(cli("compile", "--office-strict", "-f", "xlsx", "-", "-", source=src))
        link, = book.sheets["Sales"].iter(X + "drawing")
        path = book.related("xl/worksheets/sheet1.xml", link, "drawing")
        kinds = []
        for link in book.parts[path].iter(c + "chart"):
            part = book.parts[book.related(path, link, "chart")]
            plot = part.find(f".//{c}plotArea")
            shape, = [s for s in plot if s.tag.endswith("Chart")]
            kind = shape.tag.removeprefix(c)
            x, y = ("xVal", "yVal") if kind == "scatterChart" else ("cat", "val")
            if kind == "barChart":
                self.assertEqual(shape.find(c + "grouping").get("val"), "stacked")
                kind += ":" + shape.find(c + "barDir").get("val")
            kinds.append(kind)
            series = shape.findall(c + "ser")
            self.assertEqual(len(series), 2)
            for ser, col in zip(series, ["B", "C"]):
                self.assertEqual(ser.findtext(f"{c}{x}//{c}f"), "Sales!$A$2:$A$3")
                self.assertEqual(ser.findtext(f"{c}{y}//{c}f"), f"Sales!${col}$2:${col}$3")
        self.assertCountEqual(kinds, ["areaChart", "barChart:col", "barChart:bar",
                                      "doughnutChart", "radarChart", "scatterChart"])

    def test_scatter_requires_numeric_values_on_both_axes(self):
        for x, y in [('"A"', "1"), ("1", "false"), ("none", "1"), ("1", 'excel.formula("2+3")')]:
            with self.subTest(x=x, y=y):
                self.reject(f"""#excel.workbook(excel.sheet("Plot",
  excel.row({x}, {y}), excel.row(2, 3),
  charts: (excel.chart("scatter", "A1:A2", "B1:B2", at: "D1"),),
))""")

    def test_protected_sheet_with_unlocked_inputs_and_hidden_formulas(self):
        src = """#excel.workbook(
  excel.sheet("Input", protect: true, allow-sort: true, allow-filter: true, auto-filter: true,
    styles: (excel.style("C2:D2", (locked: false, hidden-formula: true)),),
    excel.row("Units", "Cost", "Total", "Override"),
    excel.row(excel.cell(3, locked: false), excel.formula("A2*2", hidden-formula: true),
              excel.formula("A2+B2"), excel.formula("A2", locked: true, hidden-formula: false)),
  ),
  excel.sheet("Open", excel.row(1)),
)"""
        book = Package(cli("compile", "--office-strict", "-f", "xlsx", "-", "-", source=src))
        self.assertIsNone(book.sheets["Open"].find(X + "sheetProtection"))
        protection = book.sheets["Input"].find(X + "sheetProtection")
        self.assertEqual(protection.get("sheet"), "1")
        self.assertEqual(protection.get("sort"), "0")
        self.assertEqual(protection.get("autoFilter"), "0")
        self.assertNotIn("password", protection.attrib)
        cells = book.cells("Input")
        for ref, locked, hidden in [("A2", "0", "0"), ("B2", "1", "1"),
                                    ("C2", "0", "1"), ("D2", "1", "0")]:
            xf = book.style(cells[ref])
            if ref != "D2":
                self.assertEqual(xf.get("applyProtection"), "1")
            flag = xf.find(X + "protection")
            flags = flag.attrib if flag is not None else {}
            self.assertEqual(flags.get("locked", "1"), locked)
            self.assertEqual(flags.get("hidden", "0"), hidden)
        self.assertEqual(cells["C2"].findtext(X + "f"), "A2+B2")

    def test_invalid_sheet_protection(self):
        for option in ["allow-sort", "allow-filter"]:
            with self.subTest(option=option):
                self.reject(f'#excel.workbook(excel.sheet("T", {option}: true, excel.row(1)))',
                            "require protect: true")
        for key in ["locked", "hidden-formula"]:
            with self.subTest(key=key):
                self.reject(f'#excel.workbook(excel.sheet("T", '
                            f'styles: (excel.style("A1", ({key}: 1,)),)))')

    def test_native_pivot_aggregates_and_cache_links(self):
        # The two groups differ in size. Averaging their averages would give 22.5, not 20.
        for aggregate, expected in [("sum", [30, 30, 60]), ("count", [2, 1, 3]),
                                    ("average", [15, 30, 20])]:
            with self.subTest(aggregate=aggregate):
                src = PIVOT.replace('aggregate: "sum"', f'aggregate: "{aggregate}"')
                book = Package(cli("compile", "--office-strict", "-f", "xlsx", "-", "-", source=src))
                cells = book.cells("Summary")
                title = aggregate.title() + " of Amount"
                self.assertEqual(book.string(cells["B1"]), title)
                self.assertEqual([book.string(cells[f"A{i}"]) for i in range(1, 5)],
                                 ["Region", "West", "East", "Grand Total"])
                self.assertEqual([float(cells[f"B{i}"].findtext(X + "v")) for i in range(2, 5)],
                                 expected)

                cache, = book.book.iter(X + "pivotCache")
                path = book.related("xl/workbook.xml", cache, "pivotCacheDefinition")
                definition = book.parts[path]
                source = definition.find(f"{X}cacheSource/{X}worksheetSource")
                self.assertEqual(source.get("name"), "SalesData")
                self.assertEqual([f.get("name") for f in definition.iter(X + "cacheField")],
                                 ["Region", "Amount"])
                records = book.parts[book.related(path, definition, "pivotCacheRecords")]
                labels = [s.get("v") for s in definition.iter(X + "s")]
                cached = [(labels[int(r.find(X + "x").get("v"))], float(r.find(X + "n").get("v")))
                          for r in records.findall(X + "r")]
                self.assertEqual(cached, [("West", 10), ("East", 30), ("West", 20)])

                rels = book.parts["xl/worksheets/_rels/sheet2.xml.rels"]
                rel, = [r for r in rels if r.get("Type").endswith("/pivotTable")]
                table_path = posixpath.normpath(posixpath.join("xl/worksheets", rel.get("Target")))
                table = book.parts[table_path.lstrip("/")]
                self.assertEqual(table.get("cacheId"), cache.get("cacheId"))
                self.assertEqual(table.find(X + "location").get("ref"), "A1:B4")
                self.assertEqual(table.find(f"{X}rowFields/{X}field").get("x"), "0")
                data = table.find(f"{X}dataFields/{X}dataField")
                self.assertEqual(data.get("name"), title)
                self.assertEqual(data.get("fld"), "1")
                self.assertEqual(data.get("subtotal", "sum"), aggregate)

    def test_pivot_cache_text_and_multiple_sheets(self):
        src = PIVOT.replace("West", "A&B <West>").replace("East", "_x0041_")
        src = src.rstrip()[:-1] + """
  excel.pivot("Count", source: "SalesData", rows: "Region", values: "Amount", aggregate: "count"),
)"""
        book = Package(cli("compile", "--office-strict", "-f", "xlsx", "-", "-", source=src))
        caches = list(book.book.iter(X + "pivotCache"))
        self.assertEqual(len({c.get("cacheId") for c in caches}), 2)
        for cache in caches:
            path = book.related("xl/workbook.xml", cache, "pivotCacheDefinition")
            items = [s.get("v") for s in book.parts[path].iter(X + "s")]
            self.assertEqual(items, ["A&B <West>", "_x005F_x0041_"])
        self.assertEqual(book.cells("Count")["B4"].findtext(X + "v"), "3")

    def test_multi_measure_pivot_with_and_without_report_filter(self):
        for filtered in [True, False]:
            with self.subTest(filtered=filtered):
                src = MULTI_PIVOT if filtered else MULTI_PIVOT.replace('filter: "Category",', "")
                book = Package(cli("compile", "--office-strict", "-f", "xlsx", "-", "-", source=src))
                cells = book.cells("Summary")
                top = 3 if filtered else 1
                self.assertEqual(book.string(cells[f"B{top}"]), "Values")
                start = top + 1
                headers = ["Region", "Sum of Amount", "Mean", "Lowest", "Highest"]
                self.assertEqual([book.string(cells[f"{c}{start}"]) for c in "ABCDE"], headers)
                self.assertEqual([book.string(cells[f"A{start+i}"]) for i in [1, 2, 3]],
                                 ["West", "East", "Grand Total"])
                for i, expected in enumerate([[30, 15, 2, 6], [30, 30, 4, 4], [60, 20, 2, 6]], 1):
                    self.assertEqual([float(cells[f"{c}{start+i}"].findtext(X + "v"))
                                      for c in "BCDE"], expected)
                table = book.parts["xl/pivotTables/pivotTable1.xml"]
                self.assertEqual(table.find(X + "location").get("ref"), f"A{top}:E{start+3}")
                self.assertEqual(table.find(X + "location").get("firstDataRow"), "2")
                fields = list(table.iter(X + "dataField"))
                self.assertEqual([d.get("name") for d in fields], headers[1:])
                self.assertEqual([d.get("fld") for d in fields], ["1", "1", "2", "2"])
                self.assertEqual([d.get("subtotal", "sum") for d in fields],
                                 ["sum", "average", "min", "max"])
                self.assertEqual(table.find(f"{X}colFields/{X}field").get("x"), "-2")
                if filtered:
                    self.assertEqual(book.string(cells["A1"]), "Category")
                    self.assertEqual(book.string(cells["B1"]), "(All)")
                    page, = table.iter(X + "pageField")
                    self.assertEqual(page.get("fld"), "3")
                    self.assertEqual(table.find(X + "pivotFields")[3].get("axis"), "axisPage")
                else:
                    self.assertIsNone(table.find(X + "pageFields"))

    def test_pivot_multiple_row_and_column_fields(self):
        for filtered in [True, False]:
            with self.subTest(filtered=filtered):
                src = MATRIX_PIVOT if filtered else MATRIX_PIVOT.replace('filter: "rep",', "")
                book = Package(cli("compile", "--office-strict", "-f", "xlsx", "-", "-", source=src))
                cells = book.cells("Summary")
                top = 3 if filtered else 1
                first = top + 3
                self.assertEqual([book.string(cells[f"{c}{top}"]) for c in "CD"],
                                 ["quarter", "channel"])
                self.assertEqual([book.string(cells[f"{c}{top+1}"]) for c in "CEF"],
                                 ["Q1", "Q2", "Grand Total"])
                self.assertEqual([book.string(cells[f"{c}{top+2}"]) for c in "ABCDE"],
                                 ["region", "product", "Web", "Store", "Web"])
                self.assertEqual(book.string(cells[f"A{first}"]), "West")
                self.assertEqual(book.string(cells[f"A{first+2}"]), "East")
                self.assertEqual([book.string(cells[f"B{first+i}"]) for i in range(3)], ["A", "B", "B"])
                self.assertEqual(book.string(cells[f"A{first+3}"]), "Grand Total")
                # Row and column averages must use source records, ignoring missing intersections.
                expected = [[15, None, 30, 20], [40, None, None, 40], [None, 50, None, 50],
                            [70 / 3, 50, 30, 30]]
                for row, values in enumerate(expected, first):
                    for col, value in zip("CDEF", values):
                        ref = f"{col}{row}"
                        if value is None:
                            self.assertTrue(ref not in cells or cells[ref].find(X + "v") is None, ref)
                        else:
                            self.assertAlmostEqual(float(cells[ref].findtext(X + "v")), value, msg=ref)
                table = book.parts["xl/pivotTables/pivotTable1.xml"]
                location = table.find(X + "location")
                self.assertEqual(location.get("ref"), f"A{top}:F{first+3}")
                self.assertEqual(location.get("firstDataRow"), "3")
                self.assertEqual(location.get("firstDataCol"), "2")
                for name, indices in [("rowFields", ["0", "1"]), ("colFields", ["2", "3"])]:
                    self.assertEqual([f.get("x") for f in table.find(X + name)], indices)
                field, = table.iter(X + "dataField")
                self.assertEqual(field.get("fld"), "4")
                self.assertEqual(field.get("subtotal"), "average")
                if filtered:
                    self.assertEqual(book.string(cells["A1"]), "rep")
                    self.assertEqual(book.string(cells["B1"]), "(All)")
                    self.assertEqual(table.find(f"{X}pageFields/{X}pageField").get("fld"), "5")
                else:
                    self.assertIsNone(table.find(X + "pageFields"))

    def test_nested_row_pivot_without_column_axis(self):
        src = MATRIX_PIVOT.replace('columns: ("quarter", "channel"),', "")
        book = Package(cli("compile", "--office-strict", "-f", "xlsx", "-", "-", source=src))
        table = book.parts["xl/pivotTables/pivotTable1.xml"]
        self.assertEqual(table.find(X + "location").get("ref"), "A3:C7")
        self.assertIsNone(table.find(X + "colFields"))
        self.assertEqual(table.find(X + "colItems").get("count"), "1")
        cells = book.cells("Summary")
        self.assertEqual([float(cells[f"C{i}"].findtext(X + "v")) for i in range(4, 8)],
                         [20, 40, 50, 30])

    def test_nested_row_pivot_with_multiple_measures(self):
        src = MATRIX_PIVOT.replace('columns: ("quarter", "channel"),', "").replace(
            'values: "amount", aggregate: "average"',
            'values: ("amount", (field: "amount", aggregate: "average", title: "Mean"))')
        for filtered in [True, False]:
            with self.subTest(filtered=filtered):
                source = src if filtered else src.replace('filter: "rep",', "")
                book = Package(cli("compile", "--office-strict", "-f", "xlsx", "-", "-", source=source))
                table = book.parts["xl/pivotTables/pivotTable1.xml"]
                cells = book.cells("Summary")
                top = 3 if filtered else 1
                self.assertEqual(book.string(cells[f"C{top}"]), "Values")
                self.assertEqual([book.string(cells[f"{col}{top+1}"]) for col in "ABCD"],
                                 ["region", "product", "Sum of amount", "Mean"])
                self.assertEqual(book.string(cells[f"A{top+5}"]), "Grand Total")
                for i, expected in enumerate([(60, 20), (40, 40), (50, 50), (150, 30)], top + 2):
                    self.assertEqual(tuple(float(cells[f"{c}{i}"].findtext(X + "v")) for c in "CD"),
                                     expected)
                location = table.find(X + "location")
                self.assertEqual(location.get("ref"), f"A{top}:D{top+5}")
                self.assertEqual(location.get("firstDataCol"), "2")
                self.assertEqual(location.get("firstDataRow"), "2")
                self.assertEqual([f.get("x") for f in table.find(X + "rowFields")], ["0", "1"])
                self.assertEqual([f.get("x") for f in table.find(X + "colFields")], ["-2"])
                self.assertEqual([(f.get("fld"), f.get("subtotal", "sum"))
                                  for f in table.iter(X + "dataField")],
                                 [("4", "sum"), ("4", "average")])
                self.assertEqual(table.find(X + "pageFields") is not None, filtered)

    def test_pivot_column_axis_still_requires_one_measure(self):
        src = MATRIX_PIVOT.replace('values: "amount"',
                                   'values: ("amount", (field: "amount", aggregate: "sum"))')
        self.reject(src, "single measure")

    def test_invalid_pivot_axes(self):
        for key, invalid in [
            ('rows: ("region", "product")', 'rows: ()'),
            ('rows: ("region", "product")', 'rows: ("region", "region")'),
            ('columns: ("quarter", "channel")', 'columns: "product"'),
            ('columns: ("quarter", "channel")', 'columns: "rep"'),
            ('columns: ("quarter", "channel")', 'columns: "missing"'),
            ('columns: ("quarter", "channel")', 'columns: "amount"'),
            ('columns: ("quarter", "channel")', 'columns: ("quarter", "quarter")'),
            ('channel: channel', 'channel: 1'),
        ]:
            with self.subTest(invalid=invalid):
                self.assertIn(key, MATRIX_PIVOT)
                self.reject(MATRIX_PIVOT.replace(key, invalid))

    def test_invalid_pivot_measures_and_filters(self):
        for key, invalid in [
            ('filter: "Category"', 'filter: "Missing"'),
            ('filter: "Category"', 'filter: "Region"'),
            ('filter: "Category"', 'filter: "Amount"'),
            ('category: "Retail"', 'category: 1'),
            ('title: "Mean"', 'title: "Sum of Amount"'),
            ('aggregate: "average"', 'aggregate: "unknown"'),
            ('field: "Price"', 'field: "Missing"'),
            ('field: "Amount", ', ''),
            ('title: "Mean"', 'other: "Mean"'),
        ]:
            with self.subTest(invalid=invalid):
                self.assertIn(key, MULTI_PIVOT)
                self.reject(MULTI_PIVOT.replace(key, invalid))
        self.reject(PIVOT.replace('values: "Amount"', 'values: ()'))

    def test_invalid_pivot_source_fields_and_types(self):
        for key, invalid in [
            ('source: "SalesData"', 'source: "Missing"'),
            ('rows: "Region"', 'rows: "area"'),
            ('values: "Amount"', 'values: "sales"'),
            ('values: "Amount"', 'values: "Region"'),
            ('aggregate: "sum"', 'aggregate: "median"'),
            ('area: "West"', 'area: 123'),
            ('sales: 10', 'sales: "10"'),
        ]:
            with self.subTest(invalid=invalid):
                self.assertIn(key, PIVOT)
                self.reject(PIVOT.replace(key, invalid))

    def test_invalid_chart_sources_and_anchors(self):
        for option, bad in [
            ("kind", "unknown"), ("categories", "Other!A2:A4"),
            ("categories", "A1:B3"), ("categories", "A2:A3"),
            ("categories", "A2:A5"), ("categories", "A4:A2"),
            ("categories", "A0:A2"), ("values", "B3:B5"),
            ("values", "C2:C4"), ("values", "SUM(B2:B4)"),
            ("values", "[other.xlsx]Sheet1!B2:B4"), ("at", "E2:F3"),
            ("at", "E0"), ("at", "A1048577"), ("at", "XFE1"),
            ("at", "Sheet!E2"), ("at", ""),
        ]:
            with self.subTest(option=option, value=bad):
                args = dict(kind="column", categories="A2:A4", values="B2:B4", at="E2")
                args[option] = bad
                spec = 'excel.chart("{kind}", "{categories}", "{values}", at: "{at}")'
                self.reject(
                    '#excel.workbook(excel.sheet("S", charts: (' + spec.format(**args)
                    + ',), excel.row("Name", "Sales"), excel.row("East", 1), '
                    'excel.row("South", 2), excel.row("North", 3)))'
                )

    def test_structured_table(self):
        book = self.enterprise
        link, = book.sheets["Sales"].iter(X + "tablePart")
        table = book.parts[book.related("xl/worksheets/sheet1.xml", link, "table")]
        self.assertEqual(table.get("displayName"), "SalesData")
        self.assertEqual(table.get("ref"), "A1:C4")
        self.assertEqual(table.get("totalsRowCount"), "1")
        self.assertEqual(table.find(X + "autoFilter").get("ref"), "A1:C3")
        columns = list(table.iter(X + "tableColumn"))
        cells = book.cells("Sales")
        self.assertEqual([c.get("name") for c in columns], ["区域", "金额", "成本"])
        self.assertEqual([book.string(cells[a]) for a in ("A1", "B1", "C1")],
                         ["区域", "金额", "成本"])
        self.assertEqual(columns[1].get("totalsRowFunction"), "sum")
        self.assertEqual(cells["B4"].findtext(X + "f"), "SUBTOTAL(109,[金额])")
        self.assertEqual([book.string(cells[a]) for a in ("A2", "A3")], ["East", "West"])
        self.assertEqual([float(cells[a].findtext(X + "v")) for a in ("B2", "B3", "C2", "C3")],
                         [12, 15, 7, 8])
        formats = {f.get("numFmtId"): f.get("formatCode")
                   for f in book.styles.findall(f"{X}numFmts/{X}numFmt")}
        formats["2"] = "0.00"  # Built-in Excel number format.
        for ref in ["B2", "B3"]:
            self.assertEqual(formats[book.style(cells[ref]).get("numFmtId")], "0.00")

    def test_addressed_cells_mix_with_rows_tables_and_merges(self):
        src = TABLE_FUNCTION + """#excel.workbook(excel.sheet("Layout",
  excel.row("Budget"),
  cells: (
    excel.at("D3", excel.cell("Title", colspan: 2, rowspan: 2, align: "center")),
    excel.at("A5", 42),
    excel.at("$C$1", excel.formula("A5+2", result: 44)),
    excel.at("D6", "=1+1"),
  ),
  tables: (report("Sales", "B3"),),
))"""
        book = Package(cli("compile", "--office-strict", "-f", "xlsx", "-", "-", source=src))
        cells = book.cells("Layout")
        self.assertEqual(book.string(cells["A1"]), "Budget")
        self.assertEqual(book.string(cells["D3"]), "Title")
        self.assertEqual(book.string(cells["C3"]), "Revenue")
        self.assertEqual(float(cells["A5"].findtext(X + "v")), 42)
        self.assertEqual(cells["C1"].findtext(X + "f"), "A5+2")
        self.assertEqual(float(cells["C1"].findtext(X + "v")), 44)
        self.assertEqual(book.string(cells["D6"]), "=1+1")
        self.assertIsNone(cells["D6"].find(X + "f"))
        merged, = book.sheets["Layout"].iter(X + "mergeCell")
        self.assertEqual(merged.get("ref"), "D3:E4")
        self.assertEqual(book.style(cells["D3"]).find(X + "alignment").get("horizontal"), "center")

    def test_addressed_cell_conflicts_and_bounds(self):
        for args, error in [
            ('cells: (excel.at("A1", 1), excel.at("$A$1", 2))', "overlap"),
            ('excel.row(1), cells: (excel.at("A1", 2),)', "overlap"),
            ('cells: (excel.at("C3", 1), excel.at("B2", excel.cell(2, colspan: 2, rowspan: 2)))',
             "overlap"),
            ('tables: (report("Sales", "B3"),), cells: (excel.at("C5", 1),)', "overlap"),
            ('cells: (excel.at("A0", 1),)', "invalid cell reference"),
            ('cells: (excel.at("B2:D4", 1),)', "invalid cell reference"),
            ('cells: (excel.at("XFD1", excel.cell(1, colspan: 2)),)', "bounds"),
            ('cells: (excel.at("A1048576", excel.cell(1, rowspan: 2)),)', "bounds"),
        ]:
            with self.subTest(args=args):
                self.reject(TABLE_FUNCTION + f'#excel.workbook(excel.sheet("T", {args}))', error)

    def test_range_defaults_and_cell_overrides(self):
        src = """#let base = (bold: true, fill-color: rgb("#17566b"))
#excel.workbook(
  excel.sheet("One", styles: (
    excel.style("A1:C2", base),
    excel.style("C2", (italic: true,)),
  ), excel.row(1, excel.cell(2, bold: false)),
  cells: (excel.at("A2", excel.formula("A1+B1", result: 3)),)),
  excel.sheet("Two", excel.row(1)),
)"""
        book = Package(cli("compile", "--office-strict", "-f", "xlsx", "-", "-", source=src))
        cells = book.cells("One")
        def font(ref):
            return book.styles.find(X + "fonts")[int(book.style(cells[ref]).get("fontId"))]
        self.assertIsNotNone(font("A1").find(X + "b"))
        self.assertIsNone(font("B1").find(X + "b"))
        self.assertIsNotNone(font("C2").find(X + "i"))
        self.assertIsNone(font("C2").find(X + "b"))
        self.assertEqual(book.style(cells["B1"]).get("fillId"), book.style(cells["A1"]).get("fillId"))
        self.assertEqual(cells["A2"].findtext(X + "f"), "A1+B1")
        self.assertEqual(cells["A1"].get("s"), cells["A2"].get("s"))
        self.assertEqual(cells["A1"].get("s"), cells["B2"].get("s"))
        self.assertEqual(book.cells("Two")["A1"].get("s", "0"), "0")

    def test_invalid_range_styles(self):
        for spec, error in [
            ('"B2:A1", (bold: true,)', "range"),
            ('"A1:XFD1048576", (bold: true,)', "budget"),
            ('"A1", (colspan: 2,)', "formatting"),
            ('"A1", (formula: "SUM(B2:B5)",)', "formatting"),
            ('"B2", (font-size: 0,)', "font-size"),
        ]:
            with self.subTest(spec=spec):
                self.reject(f'#excel.workbook(excel.sheet("T", styles: (excel.style({spec}),)))', error)

    def test_native_column_line_combo_and_axes(self):
        c = "{http://schemas.openxmlformats.org/drawingml/2006/chart}"
        for secondary in [True, False]:
            with self.subTest(secondary=secondary):
                src = COMBO.replace("secondary: true", f"secondary: {str(secondary).lower()}")
                book = Package(cli("compile", "--office-strict", "-f", "xlsx", "-", "-", source=src))
                link, = book.sheets["Sales"].iter(X + "drawing")
                path = book.related("xl/worksheets/sheet1.xml", link, "drawing")
                link, = book.parts[path].iter(c + "chart")
                part = book.parts[book.related(path, link, "chart")]
                plot = part.find(f".//{c}plotArea")
                axes = {a.find(c + "axId").get("val") for a in plot.findall(c + "valAx")}
                self.assertEqual(len(axes), 2 if secondary else 1)
                used = set()
                for kind, col in [("barChart", "B"), ("lineChart", "C")]:
                    shape, = [s for s in plot.findall(c + kind) if s.find(c + "ser") is not None]
                    ids = {a.get("val") for a in shape.findall(c + "axId")}
                    self.assertEqual(len(ids & axes), 1)
                    used.update(ids & axes)
                    series, = shape.findall(c + "ser")
                    self.assertEqual(series.findtext(f"{c}val//{c}f"), f"Sales!${col}$2:${col}$3")
                self.assertEqual(used, axes)

    def test_combo_chart_colors_labels_legend_and_axis_titles(self):
        src = COMBO.replace('"B2:B3"', '"B2:B3", color: rgb("#126686"), data-labels: true')
        src = src.replace('secondary: true', 'secondary: true, color: "DC4821", data-labels: true')
        src = src.replace('at: "E2"', 'at: "E2", legend: "bottom", x-title: "Quarter", '
                          'y-title: "Amount", y2-title: "Ratio"')
        book = Package(cli("compile", "--office-strict", "-f", "xlsx", "-", "-", source=src))
        c = "{http://schemas.openxmlformats.org/drawingml/2006/chart}"
        a = "{http://schemas.openxmlformats.org/drawingml/2006/main}"
        chart = book.parts["xl/charts/chart1.xml"]
        self.assertEqual(chart.find(f".//{c}legend/{c}legendPos").get("val"), "b")
        plot = chart.find(f".//{c}plotArea")
        titles = {}
        for tag in ["catAx", "valAx"]:
            for axis in plot.findall(c + tag):
                title = axis.find(c + "title")
                if title is not None:
                    titles[axis.find(c + "axId").get("val")] = "".join(
                        t.text for t in title.iter(a + "t"))
        self.assertCountEqual(titles.values(), ["Quarter", "Amount", "Ratio"])
        for tag, color, label in [("barChart", "126686", "Amount"), ("lineChart", "DC4821", "Ratio")]:
            group, = [g for g in plot.findall(c + tag) if g.find(c + "ser") is not None]
            series = group.find(c + "ser")
            self.assertEqual(series.find(f"{c}spPr//{a}srgbClr").get("val").upper(), color)
            self.assertEqual(series.find(f"{c}dLbls/{c}showVal").get("val"), "1")
            self.assertIn(label, [titles.get(ax.get("val")) for ax in group.findall(c + "axId")])

    def test_chart_legend_can_be_hidden(self):
        src = COMBO.replace('at: "E2"', 'at: "E2", legend: "none"')
        book = Package(cli("compile", "-f", "xlsx", "-", "-", source=src))
        self.assertIsNone(book.parts["xl/charts/chart1.xml"].find(".//{*}legend"))

    def test_invalid_chart_appearance(self):
        for src in [
            COMBO.replace('at: "E2"', 'at: "E2", legend: "diagonal"'),
            COMBO.replace('"B2:B3"', '"B2:B3", color: "12345Z"'),
            COMBO.replace('"B2:B3"', '"B2:B3", color: rgb("#01234580")'),
            COMBO.replace("secondary: true", "secondary: false").replace(
                'at: "E2"', 'at: "E2", y2-title: "Ratio"'),
            '#excel.workbook(excel.sheet("S", excel.row("A", 1), excel.row("B", 2), '
            'charts: (excel.chart("pie", "A1:A2", "B1:B2", at: "D1", x-title: "X"),)))',
        ]:
            with self.subTest(source=src):
                self.reject(src)

    def test_invalid_combo_series(self):
        for original, replacement in [
            ('kind: "line"', 'kind: "pie"'),
            ('kind: "line", ', ''),
            ('"B2:B3"', '"B2:B3", kind: "line"'),
            ('chart("column"', 'chart("bar"'),
        ]:
            with self.subTest(replacement=replacement):
                self.assertIn(original, COMBO)
                self.reject(COMBO.replace(original, replacement))

    def test_multiple_positioned_tables(self):
        src = TABLE_FUNCTION + """#excel.workbook(
  excel.sheet("Report", excel.row("Totals"), tables: (
    report("EastSales", "B3"), report("WestSales", "D3"),
  )),
  excel.sheet("Details", table: report("NorthSales", "F7")),
)"""
        book = Package(cli("compile", "--office-strict", "-f", "xlsx", "-", "-", source=src))
        tables = {}
        for index, sheet in enumerate(book.sheets.values(), start=1):
            for link in sheet.iter(X + "tablePart"):
                path = book.related(f"xl/worksheets/sheet{index}.xml", link, "table")
                table = book.parts[path]
                tables[table.get("displayName")] = (
                    table.get("ref"), table.find(X + "autoFilter").get("ref"))
        self.assertEqual(tables, {
            "EastSales": ("B3:C5", "B3:C4"),
            "WestSales": ("D3:E5", "D3:E4"),
            "NorthSales": ("F7:G9", "F7:G8"),
        })
        self.assertEqual(book.string(book.cells("Report")["A1"]), "Totals")
        for sheet, col, row in [("Report", "C", 3), ("Report", "E", 3), ("Details", "G", 7)]:
            cells = book.cells(sheet)
            self.assertEqual(book.string(cells[f"{col}{row}"]), "Revenue")
            self.assertEqual(float(cells[f"{col}{row+1}"].findtext(X + "v")), 12)
            self.assertEqual(cells[f"{col}{row+2}"].findtext(X + "f"), "SUBTOTAL(109,[Revenue])")

    def test_table_bounds_conflicts_and_overlaps(self):
        for args, error in [
            ('tables: (report("EastSales", "B3"), report("WestSales", "C5"))', "overlap"),
            ('tables: (report("EastSales", "B3"), report("eastsales", "F3"))', "duplicate"),
            ('excel.row(excel.cell("Title", colspan: 2, rowspan: 2)), '
             'tables: (report("EastSales", "B2"),)', "overlap"),
            ('table: report("EastSales", "XFD1")', "bounds"),
            ('table: report("EastSales", "A1048575")', "bounds"),
            ('table: report("EastSales", "A0")', "invalid table cell reference"),
            ('auto-filter: true, tables: (report("EastSales", "B3"),)', "auto-filter"),
            ('table: report("EastSales", "B3"), tables: (report("WestSales", "D3"),)',
             "cannot combine"),
        ]:
            with self.subTest(args=args):
                self.reject(TABLE_FUNCTION + f'#excel.workbook(excel.sheet("T", {args}))', error)

    def test_sheet_local_print_settings(self):
        src = """#excel.workbook(
  excel.sheet("Intro", excel.row(1), print: excel.print(scale: 80, repeat-columns: "A:B")),
  excel.sheet("Q1's sales", excel.row("Total", 12), print: excel.print(
    paper: "a4", orientation: "landscape", area: "A1:G20", repeat-rows: "1:2",
    fit-width: 1, fit-height: 0,
  )),
)"""
        book = Package(cli("compile", "--office-strict", "-f", "xlsx", "-", "-", source=src))
        self.assertEqual(book.sheets["Intro"].find(X + "pageSetup").get("scale"), "80")
        sheet = book.sheets["Q1's sales"]
        self.assertEqual(sheet.find(f"{X}sheetPr/{X}pageSetUpPr").get("fitToPage"), "1")
        setup = sheet.find(X + "pageSetup")
        self.assertEqual(setup.get("paperSize"), "9")
        self.assertEqual(setup.get("orientation"), "landscape")
        self.assertEqual(setup.get("fitToWidth", "1"), "1")
        self.assertEqual(setup.get("fitToHeight"), "0")
        names = {(n.get("localSheetId"), n.get("name")): n.text
                 for n in book.book.iter(X + "definedName")}
        self.assertEqual(names, {
            ("0", "_xlnm.Print_Titles"): "Intro!$A:$B",
            ("1", "_xlnm.Print_Area"): "'Q1''s sales'!$A$1:$G$20",
            ("1", "_xlnm.Print_Titles"): "'Q1''s sales'!$1:$2",
        })

    def test_print_margins_running_content_and_manual_breaks(self):
        src = """#excel.workbook(excel.sheet("Report", excel.row(1), print: excel.print(
  header: "&LReport&R&A", footer: "&C&P / &N", scale: 90,
  margins: (left: 0.5in, right: 10mm, top: 0.9in, bottom: 0.8in, header: 0.25in, footer: 0.2in),
  row-breaks: (5, 10), column-breaks: (3,),
  center-horizontally: true, center-vertically: true,
)))"""
        book = Package(cli("compile", "--office-strict", "-f", "xlsx", "-", "-", source=src))
        sheet = book.sheets["Report"]
        self.assertEqual(sheet.findtext(f"{X}headerFooter/{X}oddHeader"), "&LReport&R&A")
        self.assertEqual(sheet.findtext(f"{X}headerFooter/{X}oddFooter"), "&C&P / &N")
        self.assertEqual(sheet.find(X + "pageSetup").get("scale"), "90")
        options = sheet.find(X + "printOptions")
        self.assertEqual(options.get("horizontalCentered"), "1")
        self.assertEqual(options.get("verticalCentered"), "1")
        margins = sheet.find(X + "pageMargins")
        for side, inches in [("left", 0.5), ("right", 10 / 25.4), ("top", 0.9),
                             ("bottom", 0.8), ("header", 0.25), ("footer", 0.2)]:
            self.assertAlmostEqual(float(margins.get(side)), inches, places=5)
        for key, ids in [("rowBreaks", ["5", "10"]), ("colBreaks", ["3"])]:
            breaks = sheet.find(X + key)
            self.assertEqual(int(breaks.get("manualBreakCount")), len(ids))
            self.assertEqual([b.get("id") for b in breaks], ids)
            self.assertTrue(all(b.get("man") == "1" for b in breaks))

    def test_invalid_print_settings(self):
        for args, error in [
            ('margins: (left: -1pt,)', "print margin"),
            ('margins: (unknown: 1in,)', "print margin"),
            ('margins: (top: 1em,)', "print margin"),
            ('row-breaks: (0,)', "row-breaks"),
            ('row-breaks: (5, 5)', "row-breaks"),
            ('column-breaks: (16385,)', "column-breaks"),
            ('column-breaks: (3,), fit-width: 1', "cannot combine"),
            ('row-breaks: (2,), fit-height: 0', "cannot combine"),
            ('header: "&L&G"', "print header"),
            ('header: "' + '\U0001f310' * 128 + '"', "print header"),
            ('area: "D3:A1"', "print area"),
            ('area: "A1:XFE10"', "print area"),
            ('repeat-rows: "0:2"', "repeat-rows"),
            ('repeat-rows: "2:1"', "repeat-rows"),
            ('repeat-columns: "A:XFE"', "repeat-columns"),
            ('orientation: "sideways"', "orientation"),
            ('paper: "unknown"', "paper"),
            ('fit-width: 65536', "fit-width"),
            ('scale: 9', "scale"),
            ('scale: 401', "scale"),
            ('scale: 100, fit-height: 1', "cannot combine"),
        ]:
            with self.subTest(args=args):
                self.reject(f'#excel.workbook(excel.sheet("T", excel.row(1), '
                            f'print: excel.print({args})))', error)

    def test_table_charts(self):
        book = self.enterprise
        chart = "{http://schemas.openxmlformats.org/drawingml/2006/chart}"
        main = "{http://schemas.openxmlformats.org/drawingml/2006/main}"
        link, = book.sheets["Sales"].iter(X + "drawing")
        path = book.related("xl/worksheets/sheet1.xml", link, "drawing")
        expected = {"barChart": ("对比", 2), "pieChart": ("收入占比", 1)}
        for anchor in book.parts[path]:
            link, = anchor.iter(chart + "chart")
            part = book.parts[book.related(path, link, "chart")]
            kind, = [k for k in expected if part.find(f".//{chart}{k}") is not None]
            title, count = expected.pop(kind)
            title_el = part.find(f"{chart}chart/{chart}title")
            self.assertEqual("".join(t.text for t in title_el.iter(main + "t")), title)
            series = list(part.iter(chart + "ser"))
            self.assertEqual(len(series), count)
            for i, ser in enumerate(series):
                self.assertEqual(ser.findtext(f"{chart}tx/{chart}v"), ["收入", "成本"][i])
                cats, vals = ser.find(chart + "cat"), ser.find(chart + "val")
                self.assertEqual(cats.findtext(f".//{chart}f"), "Sales!$A$2:$A$3")
                self.assertEqual([v.text for v in cats.iter(chart + "v")], ["East", "West"])
                col = "BC"[i]
                self.assertEqual(vals.findtext(f".//{chart}f"), f"Sales!${col}$2:${col}$3")
                self.assertEqual([float(v.text) for v in vals.iter(chart + "v")],
                                 [[12, 15], [7, 8]][i])
        self.assertFalse(expected)

    def test_validation_and_conditions(self):
        book = self.rules
        sheet = book.sheets["Rules"]
        validations = {v.get("sqref"): v for v in sheet.iter(X + "dataValidation")}
        self.assertEqual(set(validations), {"A2:A4", "B2:B4"})
        choices, score = validations["A2:A4"], validations["B2:B4"]
        self.assertEqual(choices.get("type"), "list")
        self.assertEqual(choices.findtext(X + "formula1"), '"是,否"')
        self.assertEqual(score.get("type"), "whole")
        self.assertEqual(score.get("operator", "between"), "between")
        self.assertEqual(float(score.findtext(X + "formula1")), 0)
        self.assertEqual(float(score.findtext(X + "formula2")), 100)
        rule_range, = sheet.iter(X + "conditionalFormatting")
        self.assertEqual(rule_range.get("sqref"), "B2:B4")
        rule, = rule_range.iter(X + "cfRule")
        self.assertEqual(rule.get("type"), "cellIs")
        self.assertEqual(rule.get("operator"), "greaterThanOrEqual")
        self.assertEqual(float(rule.findtext(X + "formula")), 80)
        differential = book.styles.find(X + "dxfs")[int(rule.get("dxfId"))]
        colors = differential.find(f"{X}fill/{X}patternFill")
        self.assertIn("FF00FF00", [c.get("rgb") for c in colors])

    def test_hidden_dimensions_and_heights(self):
        sheet = self.rules.sheets["Layout"]
        rows = list(sheet.iter(X + "row"))
        self.assertEqual([r.get("r") for r in rows if r.get("hidden") == "1"], ["3"])
        self.assertEqual([float(r.get("ht")) for r in rows[:2]], [24, 18])
        self.assertEqual([(c.get("min"), c.get("max")) for c in sheet.iter(X + "col")
                          if c.get("hidden") == "1"], [("2", "2")])
        cells = self.rules.cells("Layout")
        self.assertEqual(cells["B3"].findtext(X + "f"), "SUM(Rules!B2:B4)")
        self.assertEqual(cells["C2"].findtext(X + "f"), "B3/B2")

    def test_cell_and_formula_borders_and_fonts(self):
        book = self.rules
        cells = book.cells("Layout")
        for ref, size, color, edges in [
            ("A1", 14, "FF184966", dict.fromkeys(("top", "bottom", "left", "right"), "thin")),
            ("C2", 12, "FFAE3840", {"top": "double", "bottom": "thin"}),
        ]:
            style = book.style(cells[ref])
            self.assertEqual(style.find(X + "alignment").get("vertical"), "center")
            font = book.styles.find(X + "fonts")[int(style.get("fontId"))]
            self.assertEqual(font.find(X + "name").get("val"), "Arial")
            self.assertEqual(float(font.find(X + "sz").get("val")), size)
            border = book.styles.find(X + "borders")[int(style.get("borderId"))]
            for edge in ("top", "bottom", "left", "right"):
                side = border.find(X + edge)
                self.assertEqual(side.get("style"), edges.get(edge))
                if edge in edges:
                    self.assertEqual(side.find(X + "color").get("rgb"), color)

    def test_invalid_tables(self):
        src = (HERE / "enterprise.typ").read_text(encoding="utf8")
        for original, invalid in [
            ('name: "SalesData"', 'name: "Bad Name"'),
            ('data: records', 'data: ()'),
            ('key: "cost"', 'key: "missing"'),
            ('key: "cost"', 'key: "amount"'),
            ('title: "成本"', 'title: "金额"'),
            ('total: "sum"', 'total: "unknown"'),
            ('table: excel.table', 'auto-filter: true, table: excel.table'),
            ('table: excel.table', 'excel.row(1), table: excel.table'),
        ]:
            with self.subTest(invalid=invalid):
                self.assertIn(original, src)
                self.reject(src.replace(original, invalid))

    def test_invalid_chart_series(self):
        src = (HERE / "enterprise.typ").read_text(encoding="utf8")
        for original, invalid in [
            ('chart("column"', 'chart("pie"'),
            ('"成本", "C2:C3"', '"收入", "C2:C3"'),
            ('"成本", "C2:C3"', '" ", "C2:C3"'),
            ('"成本", "C2:C3"', '"成本", "C2:C4"'),
            ('excel.series("成本", "C2:C3")', '42'),
        ]:
            with self.subTest(invalid=invalid):
                self.assertIn(original, src)
                self.reject(src.replace(original, invalid))

    def test_chart_bounds_include_hidden_rows_and_columns(self):
        for anchor, setting in [("XEW1", "hidden-columns: (16384,)"),
                                ("A1048562", "hidden-rows: (1048576,)")]:
            src = ('#excel.workbook(excel.sheet("Data", excel.row("x", 2), '
                   f'charts: (excel.chart("bar", "A1", "B1", at: "{anchor}"),)'
                   ', SETTINGS))')
            cli("compile", "-f", "xlsx", "-", "-", source=src.replace("SETTINGS", ""))
            self.reject(src.replace("SETTINGS", setting), "outside the worksheet")

    def test_invalid_rules_and_dimensions(self):
        for spec in [
            'validations: (excel.validation("A1:A2", choices: ("a,b",)),)',
            'validations: (excel.validation("A1", choices: ("yes",), min: 1),)',
            'validations: (excel.validation("A1:A2", min: 9, max: 2),)',
            'validations: (excel.validation("A1:A2", min: 1), excel.validation("A2:A3", max: 4))',
            'validations: (excel.validation("A1", choices: ("x" * 256,)),)',
            'conditions: (excel.condition("XFE1", ">", 42, fill-color: "#FFFFFF"),)',
            'conditions: (excel.condition("A1", ">", 42),)',
            'conditions: (excel.condition("A1", "?", 42, font-color: "#FFFFFF"),)',
            'hidden-rows: (0,)', 'hidden-columns: (16385,)', 'heights: (1000,)',
        ]:
            with self.subTest(spec=spec):
                self.reject(f'#excel.workbook(excel.sheet("S", {spec}, excel.row(1)))')

    def test_invalid_style_properties(self):
        for prop in ['font-size: 0', 'border: "bogus"', 'valign: "bogus"',
                     'border: (bottom: "bogus")', 'border: (middle: "double")',
                     'border: "thin", border-color: "not-rgb"']:
            with self.subTest(prop=prop):
                self.reject(f'#excel.workbook(excel.sheet("S", excel.row(excel.cell(1, {prop}))))')

    def test_workbook_root(self):
        for src in ["", "Plain text", SIMPLE + "\n" + SIMPLE, SIMPLE + "\ntrailing text"]:
            with self.subTest(src=src):
                self.reject(src, "excel.workbook")

    def test_invalid_sheets(self):
        sheet = 'excel.sheet("Test", excel.row(1))'
        for name in ["", "test", "Bad/Name", "X" * 32]:
            with self.subTest(name=name):
                self.reject(f'#excel.workbook({sheet}, excel.sheet("{name}", excel.row(2)))')

    def test_invalid_sheet_settings(self):
        for option in ["widths: (0,)", "freeze-columns: 16384", "freeze-rows: 1048576"]:
            with self.subTest(option=option):
                self.reject(f'#excel.workbook(excel.sheet("S", {option}, excel.row(1)))')
        self.reject('#excel.workbook(excel.sheet("S", auto-filter: true, '
                    'excel.row(excel.cell(1, colspan: 2))))', "auto-filter")

    def test_wrong_output_target(self):
        cli("compile", "-f", "pdf", "-", "-", source=SIMPLE, error="xlsx")

    def test_expansion_limit(self):
        self.reject('#excel.workbook(excel.sheet("Test", '
                    'excel.row(excel.cell(1, colspan: 2000, rowspan: 2000))))',
                    "expanded cells")

    def test_invalid_cells(self):
        for cell in [
            'excel.cell(1, typo: true)', 'excel.cell(1, colspan: 0)',
            'excel.cell(1, rowspan: 1048577)', 'excel.cell(1, colspan: 16385)',
            'excel.cell(1, align: "bogus")', 'excel.cell(1, fill-color: "bad-color")',
            'datetime(year: 1899, month: 12, day: 1)',
            '1234567890123456', '"x" * 32768', 'excel.formula("")',
            'excel.formula("WEBSERVICE(A1)")', 'excel.formula("[other.xlsx]Data!B3")',
        ]:
            with self.subTest(cell=cell):
                self.reject(f'#excel.workbook(excel.sheet("S", excel.row({cell})))')

    def test_formula_references_and_syntax(self):
        for expr in ["SUM(A1,)", "A1+", "XFE1", "A1048577", "Missing!A1", "A1 B2",
                     "IF(A1)", "SUM(" * 65 + "1" + ")" * 65]:
            with self.subTest(expr=expr):
                self.reject(f'#excel.workbook(excel.sheet("S", excel.row(excel.formula("{expr}"))))',
                            "A1:")
        src = """#excel.workbook(
          excel.sheet("Totals", excel.row(excel.formula("SUM('Sales Data'!$B$1:$B$2)"))),
          excel.sheet("Sales Data", excel.row(1, 2), excel.row(3, 4)),
        )"""
        cells = Package(cli("compile", "-f", "xlsx", "-", "-", source=src)).cells("Totals")
        self.assertEqual(cells["A1"].findtext(X + "f"), "SUM('Sales Data'!$B$1:$B$2)")

    def test_merge_conflict(self):
        self.reject('''#excel.workbook(excel.sheet("Sheet",
            excel.row(1, excel.cell("x", rowspan: 2)),
            excel.row(excel.cell("y", colspan: 2)),
        ))''', "overlap")

    def test_invalid_input_preserves_output(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "data.xlsx"
            path.write_bytes(b"original")
            cli("compile", "-", path, source="Plain text", error="excel.workbook")
            self.assertEqual(path.read_bytes(), b"original")


if __name__ == "__main__":
    BINARY = Path(sys.argv.pop(1)).resolve()
    unittest.main(verbosity=2)
