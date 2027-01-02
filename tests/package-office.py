"""Package the tested CLI with examples, then smoke test the extracted archive."""

from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import zipfile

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
                                    "table-header", "graphics", "fields", "sections", "captions", "columns", "chapters")),
                          ("xlsx", ("sales", "types", "charts", "enterprise", "rules", "chart-gallery", "matrix"))):
        for fixture in fixtures:
            source = Path("tests") / ext / (fixture + ".typ")
            shutil.copy2(source, package)
            target = package / (fixture + "." + ext)
            subprocess.run([binary, "compile", source, target], check=True)
            target.chmod(0o644)
    # Keep imports relative so both examples use the same data and theme.
    for path in Path("tests/office-code").glob("*.typ"):
        shutil.copy2(path, package)
    # Render the example's editable Typst artwork before compiling its memo.
    subprocess.run([binary, "compile", "mark.typ", "mark.png"], cwd=package, check=True)
    (package / "mark.png").chmod(0o644)
    reports = (("review", "docx"), ("ledger", "xlsx"), ("dashboard", "xlsx"),
               ("analysis", "xlsx"), ("memo", "docx"), ("metrics", "xlsx"), ("overview", "xlsx"))
    for example, ext in reports:
        subprocess.run([binary, "compile", "--office-strict", example + ".typ",
                        example + "." + ext], cwd=package, check=True)
        (package / (example + "." + ext)).chmod(0o644)
    # Add a reusable style to a real DOCX so the template demo is self-contained.
    reference = package / "reference.docx"
    notice = """<w:style w:type="paragraph" w:customStyle="1" w:styleId="Notice">
        <w:name w:val="重点提示"/><w:basedOn w:val="Normal"/>
        <w:pPr><w:shd w:val="clear" w:fill="DBF2F2"/>
        <w:spacing w:before="160" w:after="160"/></w:pPr>
        <w:rPr><w:b/><w:color w:val="125C64"/><w:sz w:val="26"/></w:rPr>
        </w:style>"""
    with zipfile.ZipFile(package / "office.docx") as base, zipfile.ZipFile(reference, "w") as out:
        for info in base.infolist():
            data = base.read(info)
            if info.filename == "word/styles.xml":
                data = data.replace(b"</w:styles>", notice.encode() + b"</w:styles>")
            out.writestr(info, data)
    shutil.copy2("tests/docx/templates/branded.typ", package)
    subprocess.run([binary, "compile", "--office-strict", "branded.typ", "branded.docx"],
                   cwd=package, check=True)
    (package / "branded.docx").chmod(0o644)
    files = sorted(package.glob("*.docx")) + sorted(package.glob("*.xlsx"))
    subprocess.run(["dotnet", "run", "--project", "tests/openxml", "--no-build",
                    "--", *files], check=True)
    archive = shutil.make_archive(str(dist / name), archive_format, tmp, name)
    extracted = Path(tmp) / "unpacked"
    shutil.unpack_archive(archive, extracted)
    root = extracted / name
    for example, ext in (("office", "docx"), ("branded", "docx"), ("enterprise", "xlsx"),
                         ("columns", "docx"), ("chapters", "docx"), ("matrix", "xlsx"), *reports):
        subprocess.run([root / binary.name, "compile", "--office-strict",
                        example + ".typ", "check." + ext], cwd=root, check=True)
        if (root / ("check." + ext)).read_bytes() != (root / (example + "." + ext)).read_bytes():
            raise ValueError("Unpacked CLI produced different output for " + example)
