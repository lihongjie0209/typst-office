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

    def test_embedded_images(self):
        # Independent 1x1 white PNG and JPEG. No image libraries or files needed.
        png = b64decode(
            "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABAQAAAAA3bvkkAAAACklEQVQI12NoAAAAggCB3UNq9AAA"
            "AABJRU5ErkJggg=="
        )
        jpeg = b64decode(
            "/9j/4AAQSkZJRgABAQAAAAAAAAD/2wBDAAMCAgICAgMCAgIDAwMDBAYEBAQEBAgGBgUGCQgKCgkI"
            "CQkKDA8MCgsOCwkJDRENDg8QEBEQCgwSExIQEw8QEBD/wAALCAABAAEBAREA/8QAFAABAAAAAAAA"
            "AAAAAAAAAAAACf/EABQQAQAAAAAAAAAAAAAAAAAAAAD/2gAIAQEAAD8AVN//2Q=="
        )
        src = "\n\n".join(f"#image(bytes({tuple(blob)}), width: 24pt)" for blob in [png, jpeg])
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
            self.assertEqual(images, [png, jpeg])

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
