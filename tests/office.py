"""Run both CLI suites. Add --openxml to validate generated packages with .NET 8."""

import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
import zipfile


ROOT = Path(__file__).resolve().parent
BINARY = Path(sys.argv[1]).resolve()


class OfficeOutputTests(unittest.TestCase):
    def compile(self, *args, success=False):
        env = os.environ.copy()
        env.pop("TYPST_FEATURES", None)
        p = subprocess.run([BINARY, "compile", *args], capture_output=True,
                           timeout=60, env=env)
        self.assertEqual(p.returncode, 0 if success else 1, p.stderr)
        self.assertFalse(p.stdout)
        return p.stderr

    def test_shared_theme(self):
        # Edit a single source file, then inspect the native colors in both exports.
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            for source in (ROOT / "office-code").glob("*.typ"):
                (root / source.name).write_bytes(source.read_bytes())
            theme = root / "theme.typ"
            theme.write_bytes(theme.read_bytes().replace(b"17566b", b"922a41"))
            data = root / "data.typ"
            data.write_bytes(data.read_bytes().replace(b"sales: 120", b"sales: 130"))
            for example, ext, part in (("review", "docx", "word/document.xml"),
                                       ("ledger", "xlsx", "xl/styles.xml")):
                target = root / (example + "." + ext)
                self.compile("--office-strict", root / (example + ".typ"), target, success=True)
                with zipfile.ZipFile(target) as output:
                    self.assertIn(b"922A41", output.read(part))
                    if ext == "docx":
                        self.assertIn(b"280", output.read(part))
                        self.assertIn(b' w:val="20"', output.read("word/header1.xml"))
                    else:
                        self.assertIn(b"<v>130</v>", output.read("xl/worksheets/sheet1.xml"))
                if dest := os.getenv("TYPST_OFFICE_CASES"):
                    (Path(dest) / target.name).write_bytes(target.read_bytes())

    def test_strict_preserves_destination(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "out.docx"
            path.write_bytes(b"previous")
            err = self.compile("--office-strict", ROOT / "docx/graphics.typ", path)
            self.assertIn(b"PNG", err)
            self.assertEqual(path.read_bytes(), b"previous")

    def test_replacement_and_source_guard(self):
        for target, name in (("docx", "office"), ("xlsx", "sales")):
            with self.subTest(target=target), tempfile.TemporaryDirectory() as directory:
                path = Path(directory) / ("out." + target)
                path.write_bytes(b"previous")
                source = Path(directory) / "main.typ"
                content = (ROOT / target / (name + ".typ")).read_bytes()
                source.write_bytes(content)
                self.compile("-f", target, source, source)
                self.assertEqual(source.read_bytes(), content)
                self.compile("--office-strict", source, path, success=True)
                with zipfile.ZipFile(path) as output:
                    self.assertIsNone(output.testzip())
                before = path.read_bytes()
                source.write_text("#invalid-function()", encoding="utf8")
                self.compile(source, path)
                self.assertEqual(path.read_bytes(), before)
                self.assertEqual(set(Path(directory).iterdir()), {path, source})


def run_suites(directory):
    env = os.environ.copy()
    if directory:
        env["TYPST_OFFICE_CASES"] = str(directory)
    success = True
    for suite in ("docx", "xlsx"):
        result = subprocess.run([sys.executable, ROOT / suite / "run.py", BINARY], env=env)
        success &= result.returncode == 0
    result = unittest.main(argv=[sys.argv[0]], exit=False, verbosity=2)
    success &= result.result.wasSuccessful()
    if directory:
        # Include file outputs as well as the in-memory cases from the CLI suites.
        for ext in ("docx", "xlsx"):
            for source in sorted((ROOT / ext).glob("*.typ")):
                target = directory / source.with_suffix("." + ext).name
                subprocess.run([BINARY, "compile", source, target], check=True)
        packages = sorted(directory.iterdir())
        print(f"Validating {len(packages)} packages with Open XML SDK", file=sys.stderr)
        result = subprocess.run(["dotnet", "run", "--project", ROOT / "openxml",
                                 "--", *packages])
        success &= result.returncode == 0
    return success


if __name__ == "__main__":
    if "--openxml" in sys.argv[2:]:
        with tempfile.TemporaryDirectory() as tmp:
            sys.exit(0 if run_suites(Path(tmp)) else 1)
    sys.exit(0 if run_suites(None) else 1)
