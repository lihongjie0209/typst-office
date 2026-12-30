"""Package the tested CLI with examples, then smoke test the extracted archive."""

from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

binary = Path(sys.argv[1]).resolve()
platform = sys.argv[2]
name = "typst-office-" + platform
archive_format = {"windows-x64": "zip", "linux-x86_64": "gztar"}[platform]
dist = Path("dist").resolve()
dist.mkdir(exist_ok=True)

with tempfile.TemporaryDirectory() as tmp:
    package = Path(tmp) / name
    package.mkdir()
    for path in (binary, "LICENSE", "NOTICE", "tests/docx/LICENSE.typst-more",
                 "tests/office-windows.ps1", "validation.log"):
        shutil.copy2(path, package)
    shutil.copy2("OFFICE.md", package / "README.md")
    shutil.copy2("crates/typst-docx/README.md", package / "DOCX.md")
    shutil.copy2("crates/typst-xlsx/README.md", package / "XLSX.md")
    shutil.copytree("tests/openxml", package / "openxml",
                    ignore=shutil.ignore_patterns("bin", "obj", ".gitignore"))
    for ext, fixtures in (("docx", ("office", "study", "math", "math-extended",
                                    "table-header", "graphics")),
                          ("xlsx", ("sales", "types", "charts"))):
        for fixture in fixtures:
            source = Path("tests") / ext / (fixture + ".typ")
            shutil.copy2(source, package)
            target = package / (fixture + "." + ext)
            subprocess.run([binary, "compile", source, target], check=True)
            target.chmod(0o644)
    files = sorted(package.glob("*.docx")) + sorted(package.glob("*.xlsx"))
    subprocess.run(["dotnet", "run", "--project", "tests/openxml", "--no-build",
                    "--", *files], check=True)
    archive = shutil.make_archive(str(dist / name), archive_format, tmp, name)
    extracted = Path(tmp) / "unpacked"
    shutil.unpack_archive(archive, extracted)
    root = extracted / name
    for example, ext in (("office", "docx"), ("charts", "xlsx")):
        subprocess.run([root / binary.name, "compile", "--office-strict",
                        example + ".typ", "check." + ext], cwd=root, check=True)
        if (root / ("check." + ext)).read_bytes() != (root / (example + "." + ext)).read_bytes():
            raise ValueError("Unpacked CLI produced different output for " + example)
