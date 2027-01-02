"""Run with python3 tests/docx/run.py target/debug/typst after building the CLI."""

from base64 import b64decode
import hashlib
import io
import json
import os
import posixpath
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
import xml.etree.ElementTree as ET
import zipfile


SOURCE = Path(__file__).with_name("report.typ").resolve()
W = "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}"
R = "{http://schemas.openxmlformats.org/officeDocument/2006/relationships}"

PNG = b64decode(
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABAQAAAAA3bvkkAAAACklEQVQI12NoAAAAggCB3UNq9AAA"
    "AABJRU5ErkJggg=="
)


def text(element):
    return "".join(t.text or "" for t in element.iter(W + "t"))


def field_names(element):
    for child in element.iter():
        if child.tag == W + "instrText":
            yield child.text.split()[0].upper()
        elif child.tag == W + "fldSimple":
            yield child.attrib[W + "instr"].split()[0].upper()


class DocxTests(unittest.TestCase):
    def cli(self, *args, error=None, source=None):
        env = os.environ.copy()
        env.pop("TYPST_FEATURES", None)
        process = subprocess.run(
            [BINARY, *args], capture_output=True, env=env, timeout=60,
            input=source.encode() if source is not None else None,
        )
        stderr = process.stderr.decode(errors="replace")
        if error is None:
            self.assertEqual(process.returncode, 0, stderr)
            self.assertNotIn("docx export is experimental", stderr.lower())
        else:
            self.assertNotEqual(process.returncode, 0)
            self.assertIn(error, stderr)
        if (dest := os.getenv("TYPST_OFFICE_CASES")) and process.stdout.startswith(b"PK"):
            name = hashlib.sha256(process.stdout).hexdigest()[:16] + ".docx"
            (Path(dest) / name).write_bytes(process.stdout)
        return process.stdout

    def test_default_export_and_legacy_flag(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "out.docx"
            self.cli("compile", SOURCE, path)
            legacy = self.cli("compile", "--features", "docx", "-f", "docx", SOURCE, "-")
            with zipfile.ZipFile(path) as a, zipfile.ZipFile(io.BytesIO(legacy)) as b:
                self.assertCountEqual(a.namelist(), b.namelist())
                for part in a.namelist():
                    self.assertEqual(a.read(part), b.read(part), part)

    def test_template_directive_and_named_paragraph_styles(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "brand.docx"
            source = Path(tmp) / "main.typ"
            styles = f"""<w:styles xmlns:w="{W[1:-1]}">
                <w:style w:type="paragraph" w:styleId="Alert">
                    <w:name w:val="重点提示"/><w:basedOn w:val="Normal"/>
                    <w:rPr><w:color w:val="184966"/></w:rPr>
                </w:style>
            </w:styles>"""
            with zipfile.ZipFile(path, "w") as package:
                package.writestr("word/styles.xml", styles)
            source.write_text('#docx.template("brand.docx")\n'
                              '#docx.style("重点提示")[One]\n'
                              '#docx.style("Alert")[Two\n\nThree]\n'
                              'Four', encoding="utf8")
            data = self.cli("compile", "--office-strict", "-f", "docx", source, "-")
            with zipfile.ZipFile(io.BytesIO(data)) as package:
                doc = ET.fromstring(package.read("word/document.xml"))
            paragraphs = [(text(p), p.find(f"{W}pPr/{W}pStyle").get(W + "val"))
                          for p in doc.iter(W + "p") if text(p)]
            self.assertEqual(paragraphs, [("One", "Alert"), ("Two", "Alert"),
                                          ("Three", "Alert"), ("Four", "Normal")])
            self.cli("compile", "--docx-template", path, "-f", "docx", source, "-",
                     error="cannot combine")
            previous = path.read_bytes()
            self.cli("compile", source, path, error="cannot overwrite")
            self.assertEqual(path.read_bytes(), previous)
            source.write_text('#docx.template("brand.docx")\n#docx.template("brand.docx")',
                              encoding="utf8")
            self.cli("compile", "-f", "docx", source, "-", error="once")
            source.write_text('#docx.template("brand.docx")\n#docx.style("Unknown")[x]',
                              encoding="utf8")
            self.cli("compile", "-f", "docx", source, "-", error="unknown DOCX paragraph style")
            self.assertTrue(self.cli("compile", "-f", "pdf", source, "-").startswith(b"%PDF"))

    def test_template_dependencies_and_output_guards(self):
        with tempfile.TemporaryDirectory() as tmp:
            template = Path(tmp) / "source.docx"
            self.cli("compile", SOURCE, template)
            previous = template.read_bytes()
            args = ("compile", "--docx-template", template)
            self.cli(*args, SOURCE, template, error="cannot overwrite")
            self.cli(*args, SOURCE, Path(tmp) / "file.pdf", error="requires DOCX")
            self.cli(*args, "--deps", template, SOURCE, Path(tmp) / "out.docx",
                     error="cannot overwrite")
            self.assertEqual(template.read_bytes(), previous)
            deps = Path(tmp) / "deps.json"
            self.cli(*args, "--deps", deps, "--deps-format", "json", SOURCE,
                     Path(tmp) / "out.docx")
            paths = json.loads(deps.read_text(encoding="utf8"))["inputs"]
            self.assertIn(template.resolve(), [Path(p).resolve() for p in paths])

    def test_template_styles_are_canonical_and_isolated(self):
        # Word often assigns numeric style IDs even to its built-in styles.
        for normal, heading, normal_name, heading_name in [
            ("Normal", "Heading1", "Normal", "Heading 1"),
            ("4", "27", "Normal", "Heading 1"),
            ("5", "28", "正文", "标题 1"),
        ]:
            with self.subTest(heading=heading), tempfile.TemporaryDirectory() as tmp:
                xml = f"""<w:styles xmlns:w="{W[1:-1]}">
                  <w:docDefaults><w:rPrDefault><w:rPr>
                    <w:sz w:val="26"/>
                  </w:rPr></w:rPrDefault></w:docDefaults>
                  <w:style w:type="paragraph" w:styleId="{normal}" w:default="1">
                    <w:name w:val="{normal_name}"/>
                    <w:rPr><w:color w:val="332211"/></w:rPr>
                  </w:style>
                  <w:style w:type="paragraph" w:styleId="{heading}">
                    <w:name w:val="{heading_name}"/>
                    <w:basedOn w:val="{normal}"/><w:next w:val="{normal}"/>
                    <w:pPr>
                      <w:numPr><w:numId w:val="872"/></w:numPr>
                      <w:outlineLvl w:val="0"/>
                    </w:pPr>
                    <w:rPr><w:color w:val="126686"/></w:rPr>
                  </w:style>
                </w:styles>"""
                template = Path(tmp) / "参考 样式.docx"
                with zipfile.ZipFile(template, "w") as z:
                    z.writestr("word/styles.xml", xml)
                    z.writestr("word/document.xml", "<unused>Original text</unused>")
                    z.writestr("word/vbaProject.bin", b"unrelated")
                    z.writestr("word/_rels/styles.xml.rels", "<unused/>")
                data = self.cli("compile", "--docx-template", template, "-f", "docx", SOURCE, "-")
                with zipfile.ZipFile(io.BytesIO(data)) as z:
                    self.assertNotIn("word/vbaProject.bin", z.namelist())
                    self.assertNotIn("word/_rels/styles.xml.rels", z.namelist())
                    styles = ET.fromstring(z.read("word/styles.xml"))
                    doc = ET.fromstring(z.read("word/document.xml"))
                ids = [s.attrib[W + "styleId"] for s in styles.findall(W + "style")]
                self.assertEqual(len(ids), len(set(ids)))
                self.assertIn("Normal", ids)
                for level in range(1, 10):
                    self.assertIn(f"Heading{level}", ids)
                size = styles.find(f"{W}docDefaults/{W}rPrDefault/{W}rPr/{W}sz")
                self.assertEqual(size.attrib[W + "val"], "26")
                for sid, color in [("Normal", "332211"), ("Heading1", "126686")]:
                    style = styles.find(f"{W}style[@{W}styleId='{sid}']")
                    prop = style.find(f"{W}rPr/{W}color")
                    self.assertEqual(prop.attrib[W + "val"], color)
                    self.assertIsNone(style.find(f".//{W}numPr"))
                h1 = styles.find(f"{W}style[@{W}styleId='Heading1']")
                for ref in ["basedOn", "next"]:
                    self.assertEqual(h1.find(W + ref).attrib[W + "val"], "Normal")
                self.assertNotIn("Original text", text(doc))
                for name in ["Normal", "Heading1", "Heading2"]:
                    self.assertIsNotNone(doc.find(f".//{W}pStyle[@{W}val='{name}']"))

    def test_template_rejects_invalid_or_oversized_parts_without_writing_output(self):
        start = f'<w:styles xmlns:w="{W[1:-1]}">'
        end = "</w:styles>"
        for case, content in [
            ("broken ZIP", None), ("missing styles", None),
            ("malformed XML", start), ("wrong root", "<other/>"),
            ("DTD", '<!DOCTYPE styles [<!ELEMENT styles ANY>]>' + start + end),
            ("large styles", start + " " * (4 * 1024 * 1024) + end),
            ("large archive", start + end),
            ("cyclic inheritance", start + '<w:style w:type="paragraph" w:styleId="Normal">'
             '<w:name w:val="Normal"/><w:basedOn w:val="Normal"/></w:style>' + end),
        ]:
            with self.subTest(case=case), tempfile.TemporaryDirectory() as tmp:
                template = Path(tmp) / "input.docx"
                output = Path(tmp) / "output.docx"
                output.write_bytes(b"preserve this")
                if case == "broken ZIP":
                    template.write_bytes(b"PK")
                else:
                    mode = "w"
                    if case == "large archive":
                        # Sparse prefix keeps the ZIP valid without storing 64 MiB.
                        with template.open("wb") as f:
                            f.truncate(64 * 1024 * 1024)
                        mode = "a"
                    with zipfile.ZipFile(template, mode, zipfile.ZIP_DEFLATED) as z:
                        if content is not None:
                            z.writestr("word/styles.xml", content)
                self.cli("compile", "--docx-template", template, SOURCE, output, error="error:")
                self.assertEqual(output.read_bytes(), b"preserve this")

    def test_native_heading_numbering_and_reference_fields(self):
        parts = self.fixture("fields.typ")
        doc = parts["word/document.xml"]
        numbering = parts["word/numbering.xml"]
        expected = [("Introduction", 0), ("Scope", 1), ("Results", 0), ("Summary", 1)]
        headings = []
        for par in doc.iter(W + "p"):
            style = par.find(f"{W}pPr/{W}pStyle")
            if style is None or not style.attrib[W + "val"].startswith("Heading"):
                continue
            props = par.find(f"{W}pPr/{W}numPr")
            level = int(props.find(W + "ilvl").attrib[W + "val"])
            self.assertEqual(style.attrib[W + "val"], f"Heading{level + 1}")
            headings.append((text(par), level))
            num_id = props.find(W + "numId").attrib[W + "val"]
            num, = numbering.findall(f"{W}num[@{W}numId='{num_id}']")
            abstract = num.find(W + "abstractNumId").attrib[W + "val"]
            definition, = numbering.findall(f"{W}abstractNum[@{W}abstractNumId='{abstract}']")
            fmt = definition.find(f"{W}lvl[@{W}ilvl='{level}']/{W}lvlText")
            self.assertEqual(fmt.attrib[W + "val"], ["%1", "%1.%2"][level])
        self.assertEqual(headings, expected)

        anchors = {text(link): link.get(W + "anchor") for link in doc.iter(W + "hyperlink")}
        scope, summary = anchors["Back to scope"], anchors["Back to summary"]
        self.assertNotEqual(scope, summary)
        for name in [scope, summary]:
            self.assertIsNotNone(doc.find(f".//{W}bookmarkStart[@{W}name='{name}']"))
        refs = []
        for field in doc.iter(W + "instrText"):
            name, target, *switches = field.text.split()
            if name in ("REF", "PAGEREF"):
                self.assertIn(r"\h", switches)
                if name == "REF":
                    self.assertIn(r"\w", switches)
                refs.append((name, target))
        self.assertEqual(refs, [("REF", summary), ("PAGEREF", summary), ("REF", scope)])
        self.assertIn("Section 2.1", text(doc).replace("\u00a0", " "))
        self.assertIn("Section 1.1", text(doc).replace("\u00a0", " "))

    def heading_level(self, numbering, p, level):
        props = p.find(f"{W}pPr/{W}numPr")
        self.assertEqual(props.find(W + "ilvl").get(W + "val"), str(level))
        num_id = props.find(W + "numId").get(W + "val")
        num = numbering.find(f"{W}num[@{W}numId='{num_id}']")
        abstract = num.find(W + "abstractNumId").get(W + "val")
        definition = numbering.find(f"{W}abstractNum[@{W}abstractNumId='{abstract}']")
        return definition.find(f"{W}lvl[@{W}ilvl='{level}']")

    def test_chinese_numbering_keeps_titles_and_references_editable(self):
        parts = self.export("""#set heading(numbering: "一.一")
= 概况
== 进展 <progress>
See @progress.""")
        doc = parts["word/document.xml"]
        numbering = parts["word/numbering.xml"]
        headings = [p for p in doc.iter(W + "p") if p.find(f"{W}pPr/{W}numPr") is not None]
        self.assertEqual([text(p) for p in headings], ["概况", "进展"])
        for level, p in enumerate(headings):
            lvl = self.heading_level(numbering, p, level)
            self.assertEqual(lvl.find(W + "numFmt").get(W + "val"), "chineseCountingThousand")
            self.assertEqual(lvl.find(W + "lvlText").get(W + "val"), ["%1", "%1.%2"][level])
        self.assertIn("REF", field_names(doc))

    def test_prefixed_and_parenthesized_heading_fields(self):
        for pattern, fmt, label in [
            ("第1章", "decimal", "第%1章"),
            ("第一章", "chineseCountingThousand", "第%1章"),
            ("(1)", "decimal", "(%1)"),
            ("（一）", "chineseCountingThousand", "（%1）"),
        ]:
            with self.subTest(pattern=pattern):
                parts = self.export(f'#set heading(numbering: "{pattern}")\n'
                                    '= Scope <scope>\nSee @scope.')
                doc = parts["word/document.xml"]
                title, = [p for p in doc.iter(W + "p") if p.find(f"{W}pPr/{W}numPr") is not None]
                self.assertEqual(text(title), "Scope")
                level = self.heading_level(parts["word/numbering.xml"], title, 0)
                self.assertEqual(level.find(W + "numFmt").get(W + "val"), fmt)
                self.assertEqual(level.find(W + "lvlText").get(W + "val"), label)
                if pattern == "(1)":
                    # Word retains ASCII parentheses even when REF uses the strip switch.
                    self.assertNotIn("REF", field_names(doc))
                    self.assertIsNotNone(doc.find(f".//{W}hyperlink"))
                    continue
                ref, = [f.text.split() for f in doc.iter(W + "instrText")
                        if f.text.split()[0] == "REF"]
                self.assertIn(r"\w", ref)
                self.assertIn(r"\t", ref)

    def test_mixed_chinese_and_decimal_heading_levels(self):
        parts = self.export("""#set heading(numbering: "一.1")
= Scope
== Details <details>
See @details.""")
        doc = parts["word/document.xml"]
        titles = [p for p in doc.iter(W + "p") if p.find(f"{W}pPr/{W}numPr") is not None]
        self.assertEqual([text(p) for p in titles], ["Scope", "Details"])
        for depth, title in enumerate(titles):
            level = self.heading_level(parts["word/numbering.xml"], title, depth)
            self.assertEqual(level.find(W + "numFmt").get(W + "val"),
                             ["chineseCountingThousand", "decimal"][depth])
            self.assertEqual(level.find(W + "lvlText").get(W + "val"), ["%1", "%1.%2"][depth])
        self.assertIn("REF", field_names(doc))
        self.assertIn("一.1", text(doc))

    def test_unsupported_numbering_stays_literal(self):
        doc = self.export('#set heading(numbering: "1.A")\n= Scope\n== Details')["word/document.xml"]
        self.assertIsNone(doc.find(f".//{W}numPr"))
        self.assertIn("1.A", text(doc))

    def test_explicit_docx_spacing_is_scoped(self):
        src = """#set text(size: 12pt)
#set par(leading: 3pt, spacing: 5pt)
#docx.par(line: 28pt, before: 4pt, after: 6pt)[First

Second]

Ordinary"""
        doc = self.export(src)["word/document.xml"]
        paragraphs = {text(p): p.find(f"{W}pPr/{W}spacing") for p in doc.iter(W + "p") if text(p)}
        for name in ["First", "Second", "Ordinary"]:
            expected = (("atLeast", "300", "100", "100") if name == "Ordinary"
                        else ("exact", "560", "80", "120"))
            self.assertEqual(tuple(paragraphs[name].get(W + k)
                                   for k in ("lineRule", "line", "before", "after")), expected)
        pdf = self.cli("compile", "-f", "pdf", "-", "-", source=src)
        self.assertTrue(pdf.startswith(b"%PDF-"))

    def test_paragraph_pagination_flags_and_inheritance(self):
        src = """Plain

#set docx.par(keep-lines: true, widow-control: false)
#docx.par(keep-next: true, page-break-before: true, line: 18pt)[Start]

#docx.par(keep-next: false, keep-lines: false, page-break-before: false,
          widow-control: true)[Override]

Inherited"""
        doc = self.export(src)["word/document.xml"]
        flags = ["keepNext", "keepLines", "pageBreakBefore", "widowControl"]
        values = {}
        for p in doc.iter(W + "p"):
            if not text(p):
                continue
            props = p.find(W + "pPr")
            values[text(p)] = [
                node.get(W + "val", "1") if (node := props.find(W + key)) is not None else None
                for key in flags
            ]
        self.assertEqual(values, {
            "Plain": [None, None, None, None],
            "Start": ["1", "1", "1", "0"],
            "Override": ["0", "0", "0", "1"],
            "Inherited": [None, "1", None, "0"],
        })
        self.assertTrue(self.cli("compile", "-f", "pdf", "-", "-", source=src).startswith(b"%PDF-"))

    def test_invalid_docx_spacing(self):
        for args in ("line: 0pt", "line: -1pt", "before: -1pt", "after: -1pt", "line: 1585pt"):
            with self.subTest(args=args):
                data = self.cli("compile", "-f", "docx", "-", "-",
                                source=f"#docx.par({args})[Body]", error="docx.par")
                self.assertEqual(data, b"")

    def test_paragraph_indentation_and_spacing(self):
        doc = self.export("""#set text(size: 12pt)
#set par(first-line-indent: 2em, leading: 4pt, spacing: 6pt, justify: true)
First

Second""")["word/document.xml"]
        first, second = [p.find(W + "pPr") for p in doc.iter(W + "p") if text(p)]
        indent = first.find(W + "ind")
        if indent is not None:
            self.assertEqual(indent.get(W + "firstLine", "0"), "0")
        self.assertEqual(second.find(W + "ind").get(W + "firstLine"), "480")
        for props in [first, second]:
            spacing = props.find(W + "spacing")
            self.assertEqual(spacing.get(W + "before"), "120")
            self.assertEqual(spacing.get(W + "after"), "120")
            self.assertEqual(spacing.get(W + "line"), "320")
            self.assertEqual(spacing.get(W + "lineRule"), "atLeast")
            self.assertEqual(props.find(W + "jc").get(W + "val"), "both")

    def test_first_paragraph_and_hanging_indents(self):
        for settings, expected in [
            ("first-line-indent: (amount: 15pt, all: true)", {"firstLine": "300"}),
            ("hanging-indent: 9pt", {"left": "180", "hanging": "180"}),
        ]:
            with self.subTest(settings=settings):
                doc = self.export(f"#set par({settings})\nBody")["word/document.xml"]
                indent = doc.find(f".//{W}pPr/{W}ind")
                for key, value in expected.items():
                    self.assertEqual(indent.get(W + key), value)

    def test_font_fallback_tracking_and_heading_show_rule(self):
        doc = self.export("""#set text(font: ("Libertinus Serif", "SimSun"), size: 12pt, tracking: 0.5pt)
#show heading: set text(size: 19pt)
= Title
Body #text(tracking: -0.25pt)[Tight]""")["word/document.xml"]
        props = {text(r).strip(): r.find(W + "rPr") for r in doc.iter(W + "r")}
        for name, size, tracking in [("Title", "38", "10"), ("Body", "24", "10"),
                                     ("Tight", "24", "-5")]:
            with self.subTest(name=name):
                run = props[name]
                fonts = run.find(W + "rFonts")
                for key in ("ascii", "hAnsi"):
                    self.assertEqual(fonts.get(W + key).lower(), "libertinus serif")
                self.assertEqual(fonts.get(W + "eastAsia").lower(), "simsun")
                self.assertEqual(run.find(W + "spacing").get(W + "val"), tracking)
                self.assertEqual(run.find(W + "sz").get(W + "val"), size)

    def test_page_columns_and_column_breaks(self):
        src = """#set page(columns: 2, width: 500pt, margin: 50pt)
#set columns(gutter: 20pt)
Left
#colbreak()
Right
#table(columns: (100%,), [Full column])
#set page(columns: 1)
One
#colbreak()
Two"""
        doc = self.export(src)["word/document.xml"]
        first, second = doc.iter(W + "sectPr")
        cols = first.find(W + "cols")
        self.assertEqual(cols.get(W + "num"), "2")
        self.assertEqual(cols.get(W + "space"), "400")
        self.assertEqual(cols.get(W + "equalWidth"), "1")
        self.assertIsNone(second.find(W + "cols"))
        self.assertEqual([b.get(W + "type") for b in doc.iter(W + "br")], ["column", "page"])
        width, = doc.iter(W + "gridCol")
        self.assertEqual(width.get(W + "w"), "3800")

    def test_invalid_column_geometry(self):
        for count, gap, error in [(46, 0, "columns"), (2, -1, "gutter"), (3, 220, "gutter")]:
            src = (f"#set page(columns: {count}, width: 500pt, margin: 50pt)\n"
                   f"#set columns(gutter: {gap}pt)\nBody")
            with self.subTest(count=count, gap=gap):
                self.assertEqual(self.cli("compile", "-f", "docx", "-", "-",
                                          source=src, error=error), b"")

    def test_editable_anchored_textbox(self):
        wp = "{http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing}"
        wps = "{http://schemas.microsoft.com/office/word/2010/wordprocessingShape}"
        src = f"""#image(bytes({tuple(PNG)}), width: 12pt)
#docx.textbox(width: 160pt, height: 45pt, x: 10pt, y: 5pt, wrap: "square")[
  Hello *bold* _italic_ #linebreak() #underline[under]
]"""
        doc = self.export(src)["word/document.xml"]
        anchor, = doc.iter(wp + "anchor")
        ids = [node.get("id") for node in doc.iter(wp + "docPr")]
        self.assertEqual(len(set(ids)), 2)
        self.assertEqual(anchor.findtext(f"{wp}positionH/{wp}posOffset"), "127000")
        self.assertEqual(anchor.findtext(f"{wp}positionV/{wp}posOffset"), "63500")
        self.assertIsNotNone(anchor.find(wp + "wrapSquare"))
        extent = anchor.find(wp + "extent")
        self.assertEqual((extent.get("cx"), extent.get("cy")), ("2032000", "571500"))
        shape, = anchor.iter(wps + "wsp")
        self.assertEqual(shape.find(wps + "cNvSpPr").get("txBox"), "1")
        box = shape.find(f"{wps}txbx/{W}txbxContent")
        self.assertIn("Hello", text(box))
        self.assertIsNotNone(box.find(f".//{W}br"))
        for key, style in [("bold", "b"), ("italic", "i"), ("under", "u")]:
            run, = [r for r in box.iter(W + "r") if text(r).strip() == key]
            self.assertIsNotNone(run.find(f"{W}rPr/{W}{style}"))
        self.assertTrue(self.cli("compile", "-f", "pdf", "-", "-", source=src).startswith(b"%PDF-"))

    def test_invalid_textbox_dimensions_and_content(self):
        for src in ['#docx.textbox(width: 0pt)[Empty]', '#docx.textbox(height: -1pt)[Negative]',
                    '#docx.textbox[#table([A])]', '#docx.textbox[#docx.textbox[Nested]]',
                    '#docx.textbox[#link("https://example.org")[Web]]']:
            with self.subTest(src=src):
                self.assertEqual(self.cli("compile", "-f", "docx", "-", "-",
                                          source=src, error="docx.textbox"), b"")

    def test_page_selection(self):
        self.cli(
            "compile", "--format", "docx",
            "--pages", "1", SOURCE, "-", error="--pages",
        )

    def test_word_page_limits(self):
        self.export("#set page(width: 22in, height: 22in)\nBoundary")
        for param in ("width: 200cm", "height: 100cm", "margin: 23in",
                      "margin: (left: 23in)", "width: 22.01in, flipped: true"):
            with self.subTest(param=param):
                data = self.cli("compile", "-f", "docx", "-", "-",
                                source=f"#set page({param})\nOversized",
                                error="22 inches")
                self.assertEqual(data, b"")

    def test_package(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "文档.DOCX"
            self.cli("compile", SOURCE, path)
            with zipfile.ZipFile(path) as package:
                self.assertIsNone(package.testzip())
                self.assertEqual(len(package.namelist()), len(set(package.namelist())))
                xml = {
                    name: ET.fromstring(package.read(name))
                    for name in package.namelist()
                    if name.endswith((".xml", ".rels"))
                }
        types = {t.get("PartName"): t.get("ContentType") for t in xml["[Content_Types].xml"]}
        for part, kind in [("document", "document.main"), ("styles", "styles"), ("settings", "settings")]:
            self.assertEqual(
                types[f"/word/{part}.xml"],
                f"application/vnd.openxmlformats-officedocument.wordprocessingml.{kind}+xml",
            )
        main = xml["_rels/.rels"].find("{*}Relationship[@Target='word/document.xml']")
        self.assertTrue(main.get("Type").endswith("/officeDocument"))
        rels = xml["word/_rels/document.xml.rels"]
        self.assertEqual(len(rels), len({rel.get("Id") for rel in rels}))
        mode = xml["word/settings.xml"].find(f"{W}compat/{W}compatSetting")
        self.assertEqual(mode.get(W + "name"), "compatibilityMode")
        self.assertEqual(mode.get(W + "val"), "15")
        self.assertIsNotNone(rels.find("{*}Relationship[@Target='settings.xml']"))
        styles = rels.find("{*}Relationship[@Target='styles.xml']")
        self.assertTrue(styles.get("Type").endswith("/styles"))
        doc = xml["word/document.xml"]
        link = doc.find(f".//{W}hyperlink")
        self.assertEqual(text(link), "地址")
        rel = rels.find("{*}Relationship[@Id='%s']" % link.get(R + "id"))
        self.assertTrue(rel.get("Type").endswith("/hyperlink"))
        self.assertEqual(rel.get("TargetMode"), "External")
        self.assertEqual(rel.get("Target"), "https://example.org/?a=1&b=2")

        headings = []
        for p in doc.iter(W + "p"):
            style = p.find(f"{W}pPr/{W}pStyle")
            if style is not None and style.get(W + "val").startswith("Heading"):
                headings.append((style.get(W + "val"), text(p)))
        self.assertEqual(headings, [("Heading1", "实验报告"), ("Heading2", "附录")])
        for level, (name, _) in enumerate(headings):
            style = xml["word/styles.xml"].find(f"{W}style[@{W}styleId='{name}']")
            outline = style.find(f"{W}pPr/{W}outlineLvl")
            self.assertEqual(outline.get(W + "val"), str(level))

    def test_content_on_stdout(self):
        data = self.cli("compile", "-f", "docx", SOURCE, "-")
        self.assertTrue(data.startswith(b"PK"))
        with zipfile.ZipFile(io.BytesIO(data)) as package:
            doc = ET.fromstring(package.read("word/document.xml"))
        paragraphs = [text(p) for p in doc.iter(W + "p")]
        self.assertIn("输出目标docx", paragraphs)
        self.assertIn("共2个标题", paragraphs)
        self.assertIn("样本 重点 与 斜体。A & B < C > D", text(doc))
        for word, prop in [("重点", "b"), ("斜体", "i")]:
            self.assertTrue(any(
                text(run) == word and run.find(f"{W}rPr/{W}{prop}") is not None
                for run in doc.iter(W + "r")
            ), word)
        flow = "".join(
            el.text or "" if el.tag == W + "t" else
            "\f" if el.get(W + "type") == "page" else "\n"
            for el in doc.iter() if el.tag in (W + "br", W + "t")
        )
        self.assertEqual(flow.count("\f"), 1)
        before, after = flow.split("\f")
        self.assertIn("记录0\n记录1\n记录2", before)
        self.assertIn("附录", after)

    def test_introspection(self):
        args = ["--target", "docx"]
        result = self.cli(
            "eval", *args, "--in", SOURCE, "--format", "json",
            "query(heading).map(it => it.level)",
        )
        self.assertEqual(json.loads(result), [1, 2])
        result = self.cli("query", *args, SOURCE, "<report>", "--field", "level", "--one")
        self.assertEqual(json.loads(result), 1)

    # Adapted from typst-more/tests/reverse.rs (5f173f4). Keep the original
    # case names so the Studio regressions can be tracked across exporters.
    def export(self, source):
        data = self.cli("compile", "-f", "docx", "-", "-",
                        source=source)
        with zipfile.ZipFile(io.BytesIO(data)) as package:
            return {
                name: ET.fromstring(package.read(name))
                for name in package.namelist()
                if name.endswith((".xml", ".rels"))
            }

    def test_invalid_typst_returns_no_package(self):
        data = self.cli("compile", "-f", "docx", "-", "-",
                        source="#unknown-function()", error="unknown-function")
        self.assertEqual(data, b"")

    def test_discretionary_and_zero_width_characters_survive_xml_export(self):
        parts = self.export(r'#text("co\u{ad}operate\u{200b}")')
        doc = parts["word/document.xml"]
        value = "".join(
            "\u00ad" if el.tag == W + "softHyphen" else el.text or ""
            for el in doc.iter() if el.tag in (W + "t", W + "softHyphen")
        )
        self.assertEqual(value, "co\u00adoperate\u200b")

    def test_soft_wraps_become_one_editable_paragraph_with_runs(self):
        src = """#set page(width: 165pt, height: 600pt, margin: 15pt)
#set text(size: 11pt, hyphenate: false)
A sentence with *several* words wrapping across many lines in a narrow document.

Next paragraph."""
        doc = self.export(src)["word/document.xml"]
        self.assertEqual([text(p) for p in doc.iter(W + "p")], [
            "A sentence with several words wrapping across many lines in a narrow document.",
            "Next paragraph.",
        ])
        self.assertIsNone(doc.find(f".//{W}br"))
        self.assertIsNotNone(doc.find(f".//{W}b"))

    def test_chinese_soft_wrap_does_not_create_spaces(self):
        sentence = "这是一段用来验证中文自动换行的普通文字。排版结束以后应该保留完整段落。"
        src = '#set page(width: 144pt, height: 500pt, margin: 12pt)\n#set text(lang: "zh")\n'
        doc = self.export(src + sentence)["word/document.xml"]
        self.assertEqual([text(p) for p in doc.iter(W + "p")], [sentence])
        self.assertIsNone(doc.find(f".//{W}br"))

    def test_forced_break_stays_within_paragraph(self):
        doc = self.export("First#linebreak()Second\n\nLast")["word/document.xml"]
        first, last = doc.iter(W + "p")
        self.assertEqual(text(first), "FirstSecond")
        self.assertEqual(len(list(first.iter(W + "br"))), 1)
        self.assertEqual(text(last), "Last")

    def test_links_inside_a_table_keep_their_relationships(self):
        src = '#table(columns: (110pt, 110pt), [#link("https://example.org")[Example]], [Other])'
        parts = self.export(src)
        doc = parts["word/document.xml"]
        link = doc.find(f".//{W}tc//{W}hyperlink")
        self.assertIsNotNone(link)
        self.assertEqual(text(link), "Example")
        rels = parts["word/_rels/document.xml.rels"]
        rel = rels.find("{*}Relationship[@Id='%s']" % link.get(R + "id"))
        self.assertEqual(rel.get("Target"), "https://example.org")

    def test_simple_table_has_editable_cells(self):
        src = "#table(columns: (100pt, 80pt), [One], [Two], [Three], [Four])"
        doc = self.export(src)["word/document.xml"]
        self.assertEqual([text(c) for c in doc.iter(W + "tc")],
                         ["One", "Two", "Three", "Four"])

    def test_real_list_uses_numbering_part_instead_of_literal_markers(self):
        parts = self.export("- Alpha\n- Beta\n\n+ First\n+ Second")
        doc = parts["word/document.xml"]
        self.assertIn("word/numbering.xml", parts)
        self.assertEqual(len(list(doc.iter(W + "numPr"))), 4)
        self.assertEqual(text(doc), "AlphaBetaFirstSecond")

    def fixture(self, name):
        return self.export(SOURCE.with_name(name).read_text(encoding="utf8"))

    def test_page_dimensions(self):
        doc = self.fixture("styles.typ")["word/document.xml"]
        section = doc.find(f".//{W}sectPr")
        size = section.find(W + "pgSz")
        self.assertEqual(int(size.get(W + "w")), 420 * 20)
        self.assertEqual(int(size.get(W + "h")), 540 * 20)
        margin = section.find(W + "pgMar")
        for side in ["left", "top", "right", "bottom"]:
            self.assertEqual(int(margin.get(W + side)), 48 * 20)
        self.assertIn("Body with bold and accent.", text(doc))
        self.assertIn("Final paragraph.", text(doc))

    def test_editable_equations_replace_glyphs_and_fraction_bars(self):
        doc = self.fixture("math.typ")["word/document.xml"]
        math = "{http://schemas.openxmlformats.org/officeDocument/2006/math}"
        expected = {"oMath": 5, "f": 2, "sSubSup": 1, "sSub": 1, "sSup": 2, "rad": 2}
        for tag, count in expected.items():
            self.assertEqual(len(list(doc.iter(math + tag))), count, tag)
        self.assertIn("α", "".join(el.text or "" for el in doc.iter(math + "t")))
        self.assertIn("3", ["".join(deg.itertext()) for deg in doc.iter(math + "deg")])
        self.assertIn("ends here.", text(doc))

    def test_extended_equations_are_native_and_editable(self):
        doc = self.fixture("math-extended.typ")["word/document.xml"]
        m = "{http://schemas.openxmlformats.org/officeDocument/2006/math}"
        self.assertIsNone(doc.find(f".//{W}drawing"))
        binom, middle, overline, scripts, over, under = doc.iter(m + "oMath")

        def content(element):
            return "".join(t.text or "" for t in element.iter(m + "t"))

        def prop(element, name):
            return element.find(f".//{m}{name}").attrib[m + "val"]

        frac = binom.find(f".//{m}d/{m}e/{m}f")
        self.assertEqual(prop(frac, "type"), "noBar")
        self.assertEqual(content(frac.find(m + "num")), "n")
        self.assertEqual(content(frac.find(m + "den")), "k")
        delimiter = middle.find(m + "d")
        self.assertEqual(prop(delimiter, "sepChr"), "|")
        self.assertEqual([content(e) for e in delimiter.findall(m + "e")], ["a", "b"])
        bar = overline.find(m + "bar")
        self.assertEqual(prop(bar, "pos"), "top")
        self.assertEqual(content(bar), "b")
        pre = scripts.find(m + "sPre")
        for slot, expected in [("sub", "i"), ("sup", "j"), ("e", "X")]:
            self.assertEqual(content(pre.find(m + slot)), expected)
        for eq, kind, position, note in [
            (over, "limUpp", "top", "3"), (under, "limLow", "bot", "2"),
        ]:
            limit = eq.find(m + kind)
            group = limit.find(f"{m}e/{m}groupChr")
            self.assertEqual(prop(group, "pos"), position)
            self.assertEqual(content(limit.find(m + "lim")), note)

    def test_native_captions_and_bidirectional_references(self):
        parts = self.export("""See @second and @sales.

#figure([Chart], caption: [Overview]) <first>
#figure(table(columns: 2, [Item], [Cost]), caption: [Sales data]) <sales>
#figure([Chart], caption: [Details]) <second>

Compare @first and @sales.""")
        doc = parts["word/document.xml"]
        captions = [p for p in doc.iter(W + "p") if p.find(
            f"{W}pPr/{W}pStyle[@{W}val='Caption']") is not None]
        self.assertEqual(len(captions), 3)
        expected = [("Figure", 1, "Overview"), ("Table", 1, "Sales data"),
                    ("Figure", 2, "Details")]
        refs = [f.text.split() for f in doc.iter(W + "instrText") if f.text.strip().startswith("REF ")]
        self.assertEqual(len(refs), 4)
        targets = [r[1] for r in refs]
        self.assertEqual(len(set(targets)), 3)
        self.assertEqual(targets[1], targets[3])
        for ref in refs:
            self.assertIn(r"\h", ref)
        for p, (kind, number, title), target in zip(captions, expected, [targets[2], targets[1], targets[0]]):
            self.assertIn(title, text(p))
            self.assertIn(f"{kind} {number}", text(p).replace("\u00a0", " "))
            seq, = [f for f in p.iter(W + "instrText") if f.text.strip().startswith("SEQ ")]
            self.assertEqual(seq.text.split()[:2], ["SEQ", kind])
            start, = p.findall(f".//{W}bookmarkStart[@{W}name='{target}']")
            end, = p.findall(f".//{W}bookmarkEnd[@{W}id='{start.get(W + 'id')}']")
            nodes = list(p.iter())
            self.assertLess(nodes.index(start), nodes.index(seq))
            self.assertLess(nodes.index(seq), nodes.index(end))
        self.assertIsNotNone(parts["word/styles.xml"].find(f"{W}style[@{W}styleId='Caption']"))
        self.assertIsNotNone(doc.find(f".//{W}tbl"))

    def test_nonstandard_and_unnumbered_captions_keep_text(self):
        doc = self.export("""#figure([Body], numbering: none, caption: [Unnumbered])
#figure([Body], numbering: "I", caption: [Roman])""")["word/document.xml"]
        self.assertNotIn("SEQ", field_names(doc))
        self.assertIn("Unnumbered", text(doc))
        self.assertIn("Roman", text(doc))

    def test_table_cell_insets_and_row_pagination(self):
        doc = self.export("""#table(
  columns: 2, rows: (auto, 30pt, auto),
  inset: (left: 3pt, top: 4pt, right: 5pt, bottom: 6pt),
  table.cell(breakable: false, inset: (left: 9pt))[A], [B],
  [C], [D], [E], [F],
)""")["word/document.xml"]
        first, fixed, auto = doc.iter(W + "tr")
        self.assertIsNotNone(first.find(f"{W}trPr/{W}cantSplit"))
        self.assertIsNotNone(fixed.find(f"{W}trPr/{W}cantSplit"))
        height = fixed.find(f"{W}trPr/{W}trHeight")
        self.assertEqual(height.get(W + "val"), "600")
        self.assertEqual(height.get(W + "hRule"), "exact")
        self.assertIsNone(auto.find(f"{W}trPr/{W}trHeight"))
        self.assertIsNone(auto.find(f"{W}trPr/{W}cantSplit"))
        for cell in first.iter(W + "tc"):
            left = "180" if text(cell) == "A" else "60"
            margins = cell.find(f"{W}tcPr/{W}tcMar")
            for key, value in [("left", left), ("top", "80"), ("right", "100"), ("bottom", "120")]:
                side = margins.find(W + key)
                self.assertEqual(side.get(W + "type"), "dxa")
                self.assertEqual(side.get(W + "w"), value)

    def test_unbreakable_spanning_cell_uses_combined_height(self):
        doc = self.export("""#table(
  columns: (100pt, 100pt), rows: (30pt, 40pt),
  table.cell(rowspan: 2, breakable: false, inset: (top: 10%, left: 10%))[A],
  [B], [C],
)""")["word/document.xml"]
        first, second = doc.iter(W + "tr")
        margins = first.find(f"{W}tc/{W}tcPr/{W}tcMar")
        self.assertEqual(margins.find(W + "top").get(W + "w"), "140")
        self.assertEqual(margins.find(W + "left").get(W + "w"), "200")
        self.assertIsNotNone(first.find(f".//{W}pPr/{W}keepNext"))
        self.assertIsNone(second.find(f".//{W}pPr/{W}keepNext"))

    def test_repeated_header_table_stays_one_native_table_across_pages(self):
        doc = self.fixture("table-header.typ")["word/document.xml"]
        table, = doc.iter(W + "tbl")
        rows = [[text(c) for c in r.iter(W + "tc")] for r in table.iter(W + "tr")]
        headers = [
            i for i, row in enumerate(table.iter(W + "tr"))
            if row.find(f"{W}trPr/{W}tblHeader") is not None
        ]
        self.assertEqual(headers, [0])
        self.assertEqual(rows[0], ["Name", "Cost"])
        self.assertEqual(rows[1:], [[f"Item {i}", str(i)] for i in range(40)])
        self.assertIn("Tail", text(doc))

    def test_floating_image_positions_wrapping_and_inline_default(self):
        wp = "{http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing}"
        drawing = "{http://schemas.openxmlformats.org/drawingml/2006/main}"
        image = f'#image(bytes({tuple(PNG)}), width: 24pt, alt: "A & B")'
        modes = [("square", "wrapSquare"), ("none", "wrapNone"),
                 ("top-bottom", "wrapTopAndBottom"), ("behind", "wrapNone")]
        src = "\n\n".join([image] + [
            f'#docx.float(x: 20pt, y: 10pt, wrap: "{mode}")[{image}]' for mode, _ in modes
        ])
        parts = self.export(src)
        doc = parts["word/document.xml"]
        self.assertEqual(len(list(doc.iter(wp + "inline"))), 1)
        anchors = list(doc.iter(wp + "anchor"))
        self.assertEqual(len(anchors), len(modes))
        ids = [p.get("id") for p in doc.iter(wp + "docPr")]
        self.assertEqual(len(set(ids)), 5)
        for anchor, (mode, wrap) in zip(anchors, modes):
            with self.subTest(mode=mode):
                for axis, origin, offset in [("H", "margin", "254000"), ("V", "paragraph", "127000")]:
                    pos = anchor.find(wp + "position" + axis)
                    self.assertEqual(pos.get("relativeFrom"), origin)
                    self.assertEqual(pos.findtext(wp + "posOffset"), offset)
                self.assertEqual(anchor.get("behindDoc"), "1" if mode == "behind" else "0")
                self.assertIsNotNone(anchor.find(wp + wrap))
                if mode == "square":
                    self.assertEqual(anchor.find(wp + wrap).get("wrapText"), "bothSides")
                self.assertEqual(anchor.find(wp + "docPr").get("descr"), "A & B")
                rid = anchor.find(f".//{drawing}blip").get(R + "embed")
                rels = parts["word/_rels/document.xml.rels"]
                rel = rels.find(f"{{*}}Relationship[@Id='{rid}']")
                self.assertTrue(rel.get("Type").endswith("/image"))
        self.assertTrue(self.cli("compile", "-f", "pdf", "-", "-", source=src).startswith(b"%PDF-"))

    def test_invalid_floating_image_content(self):
        image = f'#image(bytes({tuple(PNG)}), width: 24pt)'
        for body in ["", "Only text", image + image]:
            with self.subTest(body=body):
                data = self.cli("compile", "-f", "docx", "-", "-",
                                source=f"#docx.float[{body}]", error="docx.float")
                self.assertEqual(data, b"")

        self.cli("compile", "-f", "docx", "-", "-",
                 source=f'#docx.float(wrap: "invalid")[{image}]', error="invalid")

    def test_embedded_images(self):
        # Independent 1x1 white PNG and JPEG. No image libraries or files needed.
        jpeg = b64decode(
            "/9j/4AAQSkZJRgABAQAAAAAAAAD/2wBDAAMCAgICAgMCAgIDAwMDBAYEBAQEBAgGBgUGCQgKCgkI"
            "CQkKDA8MCgsOCwkJDRENDg8QEBEQCgwSExIQEw8QEBD/wAALCAABAAEBAREA/8QAFAABAAAAAAAA"
            "AAAAAAAAAAAACf/EABQQAQAAAAAAAAAAAAAAAAAAAAD/2gAIAQEAAD8AVN//2Q=="
        )
        src = "\n\n".join(f"#image(bytes({tuple(blob)}), width: 24pt)" for blob in [PNG, jpeg])
        data = self.cli("compile", "-f", "docx", "-", "-", source=src)
        with zipfile.ZipFile(io.BytesIO(data)) as package:
            doc = ET.fromstring(package.read("word/document.xml"))
            rels = ET.fromstring(package.read("word/_rels/document.xml.rels"))
            drawing = "{http://schemas.openxmlformats.org/drawingml/2006/main}"
            images = []
            for blip in doc.iter(drawing + "blip"):
                rel = rels.find("{*}Relationship[@Id='%s']" % blip.get(R + "embed"))
                self.assertTrue(rel.get("Type").endswith("/image"))
                images.append(package.read("word/" + rel.get("Target")))
            self.assertEqual(images, [PNG, jpeg])

    def test_table(self):
        doc = self.fixture("structures.typ")["word/document.xml"]
        table = doc.find(f".//{W}tbl")
        self.assertIsNotNone(table)
        self.assertEqual(len(table.findall(f"{W}tblGrid/{W}gridCol")), 3)
        rows = [row.findall(W + "tc") for row in table.findall(W + "tr")]
        self.assertEqual([[text(cell) for cell in row] for row in rows], [
            ["合并列", "尾列"], ["合并行", "甲", "乙"], ["", "丙", "丁"],
        ])
        span = rows[0][0].find(f"{W}tcPr/{W}gridSpan")
        self.assertEqual(span.get(W + "val"), "2")
        for row, expected in zip(rows[1:], ["restart", "continue"]):
            merge = row[0].find(f"{W}tcPr/{W}vMerge")
            self.assertIsNotNone(merge)
            self.assertEqual(merge.get(W + "val", "continue"), expected)

    def test_lists(self):
        parts = self.fixture("structures.typ")
        numbering = parts["word/numbering.xml"]
        kinds = {
            n.get(W + "abstractNumId"): n
            for n in numbering.findall(W + "abstractNum")
        }
        instances = {
            n.get(W + "numId"): kinds[n.find(W + "abstractNumId").get(W + "val")]
            for n in numbering.findall(W + "num")
        }
        items = []
        for p in parts["word/document.xml"].iter(W + "p"):
            num = p.find(f"{W}pPr/{W}numPr")
            if num is not None:
                level = num.find(W + "ilvl").get(W + "val")
                definition = instances[num.find(W + "numId").get(W + "val")]
                fmt = definition.find(f"{W}lvl[@{W}ilvl='{level}']/{W}numFmt")
                items.append((text(p), level, fmt.get(W + "val")))
        self.assertEqual(items, [
            ("项目甲", "0", "bullet"), ("子项", "1", "bullet"),
            ("项目乙", "0", "bullet"), ("步骤一", "0", "decimal"),
            ("步骤二", "0", "decimal"),
        ])

    def test_styles_and_show(self):
        doc = self.fixture("structures.typ")["word/document.xml"]
        self.assertIn("替换TEMPLATE", text(doc))
        props = {text(run).strip(): run.find(W + "rPr") for run in doc.iter(W + "r")}
        self.assertIsNotNone(props["下划线"].find(W + "u"))
        self.assertIsNotNone(props["删除线"].find(W + "strike"))
        styled = props["格式"]
        self.assertEqual(styled.find(W + "sz").get(W + "val"), "28")
        self.assertEqual(styled.find(W + "color").get(W + "val").upper(), "2168BA")
        fonts = styled.find(W + "rFonts")
        for attr in ["ascii", "eastAsia"]:
            self.assertEqual(fonts.get(W + attr).lower(), "libertinus serif")

    def office(self):
        # Every test reads the same fixture. Compile only once per suite run.
        if not hasattr(type(self), "_office"):
            type(self)._office = self.fixture("office.typ")
        return self._office

    def test_all_internal_relationships_resolve(self):
        parts = self.office()
        for path, node in parts.items():
            if not path.endswith(".rels"):
                continue
            self.assertEqual(len(node), len({rel.attrib["Id"] for rel in node}), path)
            base = posixpath.dirname(posixpath.dirname(path))
            for rel in node:
                if rel.get("TargetMode") == "External":
                    continue
                target = posixpath.normpath(posixpath.join(base, rel.attrib["Target"]))
                self.assertIn(target.lstrip("/"), parts, path)

    def test_graphic_fallbacks_and_native_math(self):
        data = self.cli("compile", "-f", "docx", SOURCE.with_name("graphics.typ"), "-")
        with zipfile.ZipFile(io.BytesIO(data)) as package:
            doc = ET.fromstring(package.read("word/document.xml"))
            rels = ET.fromstring(package.read("word/_rels/document.xml.rels"))
            math = "{http://schemas.openxmlformats.org/officeDocument/2006/math}"
            self.assertEqual(len(list(doc.iter(math + "f"))), 1)
            drawing = "{http://schemas.openxmlformats.org/drawingml/2006/main}"
            images = list(doc.iter(drawing + "blip"))
            self.assertEqual(len(images), 4)
            for blip in images:
                rel, = rels.findall("{*}Relationship[@Id='%s']" % blip.attrib[R + "embed"])
                self.assertTrue(rel.attrib["Type"].endswith("/image"))
                image = package.read("word/" + rel.attrib["Target"])
                self.assertTrue(image.startswith(b"\x89PNG\r\n\x1a\n"))
                self.assertGreater(int.from_bytes(image[16:20], "big"), 0)
                self.assertGreater(int.from_bytes(image[20:24], "big"), 0)

    def test_oversized_graphic_returns_no_package(self):
        data = self.cli("compile", "-f", "docx", "-", "-",
                        source="#rect(width: 10000pt, height: 10000pt)", error="too large")
        self.assertEqual(data, b"")

    def part(self, parts, name, rid=None):
        rels = parts["word/_rels/document.xml.rels"]
        matches = [
            r for r in rels if r.get("Type").endswith("/" + name)
            and (rid is None or r.get("Id") == rid)
        ]
        self.assertEqual(len(matches), 1, (name, rid))
        target = "word/" + matches[0].get("Target")
        types = parts["[Content_Types].xml"]
        override = types.find(f"{{*}}Override[@PartName='/{target}']")
        self.assertIsNotNone(override, target)
        self.assertTrue(override.get("ContentType").endswith(f".{name}+xml"))
        return parts[target]

    def running(self, parts, section, kind):
        ref = section.find(W + kind + "Reference")
        self.assertIsNotNone(ref, kind)
        return self.part(parts, kind, ref.attrib[R + "id"])

    def test_native_running_content_is_separate_and_has_live_fields(self):
        parts = self.office()
        doc = parts["word/document.xml"]
        section, = doc.iter(W + "sectPr")
        header = self.running(parts, section, "header")
        footer = self.running(parts, section, "footer")
        self.assertIn("项目报告 · 归档版", text(header))
        self.assertNotIn("项目报告", text(doc))
        self.assertEqual(list(field_names(footer)), ["PAGE", "NUMPAGES"])
        self.assertIn("/", text(footer))

    def test_first_and_even_page_running_content(self):
        parts = self.export("""#set page(header: [Odd], numbering: "1 / 1")
#docx.section(first-header: [Cover], even-header: [Even],
              first-footer: [Cover foot], even-footer: [Even foot])
Body""")
        doc = parts["word/document.xml"]
        section, = doc.iter(W + "sectPr")
        self.assertIsNotNone(section.find(W + "titlePg"))
        self.assertIsNotNone(parts["word/settings.xml"].find(W + "evenAndOddHeaders"))
        for kind in ["header", "footer"]:
            refs = {r.get(W + "type"): self.part(parts, kind, r.get(R + "id"))
                    for r in section.findall(W + kind + "Reference")}
            self.assertEqual(set(refs), {"first", "even", "default"})
            suffix = " foot" if kind == "footer" else ""
            self.assertEqual(text(refs["first"]), "Cover" + suffix)
            self.assertEqual(text(refs["even"]), "Even" + suffix)
            if kind == "header":
                self.assertEqual(text(refs["default"]), "Odd")
            else:
                self.assertEqual(list(field_names(refs["default"])), ["PAGE", "NUMPAGES"])
        self.assertEqual(text(doc), "Body")

    def test_section_page_numbers_and_start_modes(self):
        parts = self.export("""#set page(numbering: "1")
#docx.section(page-start: 1, page-format: "lower-roman")
Preface
#docx.section(page-start: 7, page-format: "decimal", start: "odd-page")
Body
#docx.section(page-start: 2, page-format: "upper-letter", start: "even-page")
Annex
#docx.section(page-format: "lower-letter", start: "continuous")
Continuation""")
        sections = list(parts["word/document.xml"].iter(W + "sectPr"))
        self.assertEqual(len(sections), 4)
        for section, (start, fmt, mode) in zip(sections, [
            ("1", "lowerRoman", None), ("7", "decimal", "oddPage"),
            ("2", "upperLetter", "evenPage"), (None, "lowerLetter", "continuous"),
        ]):
            numbering = section.find(W + "pgNumType")
            self.assertEqual(numbering.get(W + "start"), start)
            self.assertEqual(numbering.get(W + "fmt"), fmt)
            if mode is not None:
                self.assertEqual(section.find(W + "type").get(W + "val"), mode)
            footer = self.running(parts, section, "footer")
            self.assertIn("PAGE", field_names(footer))

    def test_section_numbering_boundaries_and_reset(self):
        src = """#docx.section(page-start: 0, page-format: "upper-roman")
Front matter
#docx.section(page-start: 32767, start: "next-page")
Last
#docx.section()
Reset"""
        doc = self.export(src)["word/document.xml"]
        first, last, reset = doc.iter(W + "sectPr")
        self.assertEqual(first.find(W + "pgNumType").get(W + "start"), "0")
        self.assertEqual(first.find(W + "pgNumType").get(W + "fmt"), "upperRoman")
        self.assertEqual(last.find(W + "pgNumType").get(W + "start"), "32767")
        self.assertEqual(last.find(W + "type").get(W + "val"), "nextPage")
        self.assertIsNone(reset.find(W + "pgNumType"))
        self.assertTrue(self.cli("compile", "-f", "pdf", "-", "-", source=src).startswith(b"%PDF-"))

    def test_geometry_change_does_not_restart_section_numbering(self):
        doc = self.export("""#docx.section(page-start: 5, page-format: "lower-roman")
First
#set page(margin: 12pt)
Second""")["word/document.xml"]
        first, second = doc.iter(W + "sectPr")
        self.assertEqual(first.find(W + "pgNumType").get(W + "start"), "5")
        self.assertIsNone(second.find(W + "pgNumType").get(W + "start"))
        self.assertEqual(second.find(W + "pgNumType").get(W + "fmt"), "lowerRoman")

    def test_invalid_section_settings(self):
        for option in ['page-start: -1', 'page-start: 32768', 'page-format: "unknown"',
                       'start: "unknown"']:
            with self.subTest(option=option):
                data = self.cli("compile", "-f", "docx", "-", "-",
                                source=f"#docx.section({option})\nBody", error="error:")
                self.assertEqual(data, b"")

    def test_reset_section_does_not_inherit_even_header(self):
        parts = self.export("""#set page(header: [Standard])
#docx.section(first-header: [Cover], even-header: [Even])
One
#docx.section()
Two""")
        sections = list(parts["word/document.xml"].iter(W + "sectPr"))
        self.assertEqual(len(sections), 2)
        self.assertIsNone(sections[1].find(W + "titlePg"))
        even, = sections[1].findall(f"{W}headerReference[@{W}type='even']")
        self.assertEqual(text(self.part(parts, "header", even.get(R + "id"))), "Standard")

    def test_changing_running_contents_starts_a_section(self):
        src = '''#set page(header: [First header], footer: [First footer])
One
#set page(header: [Second header], footer: [Second footer])
Two'''
        parts = self.export(src)
        doc = parts["word/document.xml"]
        sections = list(doc.iter(W + "sectPr"))
        self.assertEqual(len(sections), 2)
        for section, label in zip(sections, ["First", "Second"]):
            for kind in ["header", "footer"]:
                part = self.running(parts, section, kind)
                self.assertIn(f"{label} {kind}", text(part))
                self.assertNotIn(f"{label} {kind}", text(doc))

    def test_native_notes_use_references_and_keep_their_own_links(self):
        parts = self.office()
        doc = parts["word/document.xml"]
        refs = [ref.attrib[W + "id"] for ref in doc.iter(W + "footnoteReference")]
        self.assertEqual(len(refs), 2)
        self.assertEqual(len(set(refs)), 2)
        notes = self.part(parts, "footnotes")
        for ref, body in zip(refs, ["金额单位为人民币", "两项支出均已复核"]):
            note, = notes.findall(f"{W}footnote[@{W}id='{ref}']")
            self.assertIsNotNone(note.find(f".//{W}footnoteRef"))
            self.assertIn(body, text(note))
            self.assertNotIn(body, text(doc))
        link, = notes.iter(W + "hyperlink")
        self.assertEqual(text(link), "原始记录")
        rels = parts["word/_rels/footnotes.xml.rels"]
        rel, = rels.findall("{*}Relationship[@Id='%s']" % link.attrib[R + "id"])
        self.assertTrue(rel.get("Type").endswith("/hyperlink"))
        self.assertEqual(rel.get("TargetMode"), "External")
        self.assertEqual(rel.get("Target"), "https://example.org/?a=1&b=2")

    def test_empty_footnote_does_not_leave_a_dangling_reference(self):
        parts = self.export("Before#footnote[] after")
        doc = parts["word/document.xml"]
        ref, = doc.iter(W + "footnoteReference")
        ref_id = ref.attrib[W + "id"]
        notes = self.part(parts, "footnotes")
        self.assertIsNotNone(notes.find(f"{W}footnote[@{W}id='{ref_id}']"))

    def test_internal_links_and_references_resolve_to_bookmarks(self):
        doc = self.office()["word/document.xml"]
        starts = list(doc.iter(W + "bookmarkStart"))
        names = [el.attrib[W + "name"] for el in starts]
        ids = [el.attrib[W + "id"] for el in starts]
        self.assertEqual(len(set(names)), len(names))
        self.assertEqual(len(set(ids)), len(ids))
        self.assertCountEqual(ids, [el.attrib[W + "id"] for el in doc.iter(W + "bookmarkEnd")])
        links = list(doc.iter(W + "hyperlink"))
        for link in links:
            if W + "anchor" in link.attrib:
                self.assertIn(link.attrib[W + "anchor"], names)
        back, = [el for el in links if text(el) == "返回项目概况"]
        anchor = back.attrib[W + "anchor"]
        self.assertTrue(any(
            el.get(W + "anchor") == anchor and "小节" in text(el)
            for el in links
        ))

    def test_native_outline_has_cached_heading_text(self):
        doc = self.office()["word/document.xml"]
        self.assertEqual(list(field_names(doc)).count("TOC"), 1)
        body = text(doc)
        self.assertIn("项目概况", body[:body.index("本报告涵盖")])
        self.assertIn("审核记录", body[:body.index("本报告涵盖")])
        self.assertGreaterEqual(body.count("审核记录"), 2)

    def test_fixed_column_widths_and_cell_fills(self):
        doc = self.office()["word/document.xml"]
        table, = doc.iter(W + "tbl")
        widths = [int(col.attrib[W + "w"]) for col in table.iter(W + "gridCol")]
        self.assertEqual(widths, [2200, 1400])
        for i, row in enumerate(table.iter(W + "tr")):
            for cell in row.iter(W + "tc"):
                shading = cell.find(f"{W}tcPr/{W}shd")
                fill = shading.get(W + "fill", "").upper() if shading is not None else ""
                self.assertEqual(fill == "C2E0ED", i == 0)

    def test_borderless_cell_alignment(self):
        doc = self.export("#table(stroke: none, align: center + horizon, [X])")["word/document.xml"]
        cell, = doc.iter(W + "tc")
        border = cell.find(f"{W}tcPr/{W}tcBorders/{W}top")
        self.assertEqual(border.attrib[W + "val"], "nil")
        self.assertEqual(cell.find(f"{W}tcPr/{W}vAlign").attrib[W + "val"], "center")
        self.assertEqual(cell.find(f".//{W}jc").attrib[W + "val"], "center")

    def test_eval_target(self):
        result = self.cli("eval", "--target", "docx",
                          "--format", "json", "target()")
        self.assertEqual(json.loads(result), "docx")

    def test_existing_targets(self):
        pdf = self.cli("compile", SOURCE, "-")
        self.assertTrue(pdf.startswith(b"%PDF-"))
        html = self.cli("compile", "--features", "html", "-f", "html", SOURCE, "-")
        self.assertIn("输出目标html", html.decode())


if __name__ == "__main__":
    BINARY = Path(sys.argv.pop(1)).resolve()
    unittest.main(verbosity=2)
