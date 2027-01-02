"""Stage the native SDK outside the upstream workspace. Requires Python 3.11 and toml."""
from pathlib import Path
import re
import shutil
import sys
import subprocess
import tomllib

import toml

ROOT = Path(__file__).resolve().parents[1]
SDK = ROOT / "sdk"
VERSION = "0.3.0"
REPO = "https://github.com/lihongjie0209/typst-office"
INTERNAL = ["typst-utils", "typst-macros", "typst-syntax", "typst-library"]
MODULES = ["typst", "typst-eval", "typst-layout", "typst-realize", "typst-html",
           "typst-render", "typst-svg", "typst-pdf", "typst-docx", "typst-xlsx"]
REGISTRY = {
    "typst-timing": "0.15.1", "typst-assets": "0.15.1", "codex": "0.3.0",
    "hayro": "0.7.1", "hayro-svg": "0.7.0", "hayro-syntax": "0.7.2",
    "krilla": "0.8.2", "krilla-svg": "0.8.1",
}
WORKSPACE = tomllib.loads((ROOT / "Cargo.toml").read_text())["workspace"]


def package_name(name):
    return name.replace("typst-", "typst-office-")


def dependency(name, options):
    base = WORKSPACE["dependencies"][name]
    dep = dict(base) if isinstance(base, dict) else {"version": base}
    if name in INTERNAL:
        dep.update(package=package_name(name), path="../" + package_name(name),
                   version="=" + VERSION)
    elif name in REGISTRY:
        dep = {k: v for k, v in dep.items() if k in ("features", "default-features")}
        dep["version"] = "=" + REGISTRY[name]
    assert not {"git", "rev"} & dep.keys(), name
    dep.update({k: v for k, v in options.items() if k != "workspace"})
    return dep


def module(name):
    return name.replace("-", "_")


def merge_sources(src, dst, name):
    # Keep the inner module hierarchy of each exporter intact. Resolve absolute
    # references to the original crate root and to sibling crates explicitly.
    shutil.copytree(src / "src", dst)
    (dst / "lib.rs").rename(dst / "mod.rs")
    siblings = "|".join(map(module, MODULES[1:]))
    for path in dst.rglob("*.rs"):
        text = path.read_text()
        # This private trait's example imports separate upstream crates that
        # are not exposed by the SDK. Test the public README instead.
        if name == "typst" and path == dst / "mod.rs":
            text = re.sub(r"    /// ```\n    /// use typst::.*?    /// ```\n", "", text, flags=re.S)
        text = re.sub(r"\bcrate::", f"crate::{module(name)}::", text)
        text = re.sub(rf"(?<![:\w])({siblings})::", r"crate::\1::", text)
        path.write_text(text)


def stage(out, package, sources):
    public = package == "typst-office"
    dest = out / package
    dest.mkdir()
    for filename in ["LICENSE", "NOTICE"]:
        shutil.copy2(ROOT / filename, dest)
    description = ("Native Typst compiler for editable Word, Excel and PDF output"
                   if public else f"{sources[0]} for the Typst Office compiler fork")
    meta = dict(name=package, version=VERSION, edition="2024", license="Apache-2.0",
                repository=REPO, description=description, readme="README.md",
                keywords=["typst", "docx", "xlsx", "pdf"], **{"rust-version": "1.96"})
    manifest = {"package": meta, "lib": {"doctest": public, "test": False}, "dependencies": {}}
    deps = manifest["dependencies"]
    if public:
        shutil.copytree(SDK / "src", dest / "src")
        shutil.copytree(SDK / "tests", dest / "tests")
        for fixture in ["docx/columns.typ", "xlsx/matrix.typ", "docx/chapters.typ", "office-code/overview.typ"]:
            shutil.copy2(ROOT / "tests" / fixture, dest / "tests")
        shutil.copy2(SDK / "README.md", dest)
        deps["typst-assets"] = dependency("typst-assets", {"features": ["fonts"]})
    else:
        (dest / "README.md").write_text(
            f"# {package}\n\nInternal dependency of [typst-office]({REPO}). "
            "Use the typst-office crate in applications.\n")
    for name in sources:
        src = ROOT / "crates" / name
        original = tomllib.loads((src / "Cargo.toml").read_text())
        if public:
            merge_sources(src, dest / "src" / module(name), name)
        else:
            shutil.copytree(src / "src", dest / "src")
            if name == "typst-utils":
                version = dest / "src" / "version.rs"
                engine = WORKSPACE["package"]["version"]
                version.write_text(version.read_text().replace('env!("TYPST_VERSION")', f'"{engine}"'))
            if (src / "translations").exists():
                shutil.copytree(src / "translations", dest / "translations")
            manifest["lib"].update(original.get("lib", {}))
            if "features" in original:
                manifest["features"] = original["features"]
        for key, options in original["dependencies"].items():
            if key in MODULES:
                continue
            spec = dependency(key, options)
            if key in deps:
                assert all(deps[key].get(k) == v for k, v in spec.items()), key
            else:
                deps[key] = spec
        for target, config in original.get("target", {}).items():
            manifest.setdefault("target", {})[target] = {
                "dependencies": {k: dependency(k, v) for k, v in config["dependencies"].items()}
            }
    if public:
        deps["cap-std"] = {"version": "3.4.6"}
        deps["fontdb"] = {"version": "0.23"}
        deps["serde_json"] = dependency("serde_json", {})
        deps["rayon"] = dependency("rayon", {})
        # Krilla 0.8.2 has no PDF widget support. Fail explicitly for forms.
        subprocess.run(["git", "apply", str(SDK / "compat/krilla.patch")], cwd=dest, check=True)
        (dest / "src/typst_pdf/form.rs").unlink()
        shutil.copy2(SDK / "compat/space_discarding.rs", dest / "src")
        spaces = dest / "src/typst_realize/spaces.rs"
        spaces.write_text(spaces.read_text().replace("codex::space_discarding", "crate::space_discarding"))
    (dest / "Cargo.toml").write_text(toml.dumps(manifest))


def main():
    out = Path(sys.argv[1]).resolve()
    out.mkdir(parents=True, exist_ok=True)
    if out.is_relative_to(ROOT):
        raise ValueError("Stage packages outside the source checkout")
    for name in INTERNAL:
        stage(out, package_name(name), [name])
    stage(out, "typst-office", MODULES)
    shutil.copy2(SDK / "registry.lock", out / "Cargo.lock")
    (out / "Cargo.toml").write_text('[workspace]\nmembers = ["typst-office*"]\nresolver = "2"\n')


if __name__ == "__main__":
    main()
