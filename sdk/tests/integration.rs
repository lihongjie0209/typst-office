use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use serde::Serialize;
use serde_json::json;
use typst_office::{Compiler, Format};

/// Each test owns its directory without changing the process working directory.
struct Project(PathBuf);

impl Project {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let pid = std::process::id();
        let serial = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("typst-office-{pid}-{serial}"));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }

    fn root(&self) -> &Path {
        &self.0
    }

    fn write(&self, file: &str, text: &str) {
        let path = self.root().join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        fs::remove_dir_all(self.root()).unwrap();
    }
}

#[test]
fn struct_and_json_values_retain_typst_types() {
    #[derive(Serialize)]
    struct Report {
        #[serde(rename = "account id")]
        id: String,
        rows: Vec<serde_json::Value>,
        comment: Option<String>,
        limits: [i64; 2],
    }

    let data = Report {
        id: "001-测试".into(),
        rows: vec![json!({"active": true, "units": 7, "price": 2.5, "extra": null})],
        comment: None,
        limits: [i64::MIN, i64::MAX],
    };
    let src = r#"#let d = sys.inputs.data
#assert.eq(d.at("account id"), "001-测试")
#assert.eq(d.comment, none)
#assert.eq(d.limits, (-9223372036854775807 - 1, 9223372036854775807))
#let row = d.rows.first()
#assert.eq(type(row.units), int)
#assert.eq(type(row.price), float)
#assert.eq(row.extra, none)
#assert.eq(row.active, true)
#assert.eq(row.units * row.price, 17.5)
Report"#;
    let compiler = Compiler::new();
    let report = compiler
        .source(src)
        .data(&data)
        .unwrap()
        .compile(Format::Docx)
        .unwrap();
    assert!(report.bytes.starts_with(b"PK"));
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    assert!(
        compiler
            .source(src)
            .data(&data)
            .unwrap()
            .pdf()
            .unwrap()
            .starts_with(b"%PDF-")
    );
}

#[test]
fn invalid_numbers_and_non_string_keys_fail_when_binding_data() {
    let compiler = Compiler::new();
    assert!(compiler.source("Body").data(&u64::MAX).is_err());
    assert!(compiler.source("Body").data(&(i64::MIN as i128 - 1)).is_err());
    assert!(compiler.source("Body").data(&u128::MAX).is_err());
    let map = std::collections::BTreeMap::from([(42, true)]);
    assert!(compiler.source("Body").data(&map).is_err());
    for number in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(compiler.source("Body").data(&vec![Some(number)]).is_err());
    }
}

#[test]
fn data_is_owned_literal_text_and_scoped_to_one_request() {
    let compiler = Compiler::new();
    let src = r##"#assert.eq(sys.inputs.data, "#panic()")
#sys.inputs.data"##;
    let request = {
        let input = String::from("#panic()");
        compiler.source(src).data(&input).unwrap()
    };
    assert!(compiler.source(src).data(&"other").unwrap().docx().is_err());
    assert!(request.docx().unwrap().starts_with(b"PK"));
    assert!(compiler.source(src).docx().is_err());
    compiler
        .docx(
            r#"#assert(not ("data" in sys.inputs))
Plain"#,
        )
        .unwrap();
}

#[test]
fn shared_compiler_keeps_concurrent_inputs_separate() {
    let compiler = &Compiler::new();
    thread::scope(|scope| {
        for n in 0..6 {
            scope.spawn(move || {
                let source = format!("#assert.eq(sys.inputs.data.id, {n})\nReport");
                let bytes = compiler
                    .source(&source)
                    .data(&json!({"id": n}))
                    .unwrap()
                    .docx()
                    .unwrap();
                assert!(bytes.starts_with(b"PK"));
            });
        }
    });
}

#[test]
fn disk_access_requires_an_explicit_root() {
    let compiler = Compiler::builder().system_fonts(false).build().unwrap();
    assert!(Path::new("tests/columns.typ").is_file());
    assert!(compiler.document("tests/columns.typ").docx().is_err());
    assert!(compiler.source(r#"#read("tests/columns.typ")"#).docx().is_err());
}

#[test]
fn virtual_document_resolves_sibling_imports_and_data() {
    let mut compiler = Compiler::new();
    let src = r#"#import "rows.typ": make
#excel.workbook(excel.sheet("Data", make(sys.inputs.data)))"#;
    compiler
        .add_file("sub/workbook.typ", src.as_bytes().to_vec())
        .unwrap();
    compiler
        .add_file(
            "sub/rows.typ",
            br#"#let make(d) = excel.row(d.label, d.amount)"#.to_vec(),
        )
        .unwrap();
    let data = json!({"label": "Books", "amount": 42});
    let bytes = compiler
        .document("sub/workbook.typ")
        .data(&data)
        .unwrap()
        .xlsx()
        .unwrap();
    assert!(bytes.starts_with(b"PK"));
    assert!(compiler.source(src).data(&data).unwrap().xlsx().is_err());
    let src =
        r#"#excel.workbook(excel.sheet("Data", excel.row(sys.inputs.data.amount)))"#;
    assert!(
        compiler
            .source(src)
            .data(&data)
            .unwrap()
            .xlsx()
            .unwrap()
            .starts_with(b"PK")
    );
}

#[test]
fn documents_reread_sources_imports_and_assets_between_requests() {
    let dir = Project::new();
    dir.write(
        "sub/report.typ",
        r#"#import "check.typ": check
#check(sys.inputs.data)
Report"#,
    );
    dir.write(
        "sub/check.typ",
        r#"#let check(expected) = assert.eq(read("../value.txt"), expected)"#,
    );
    dir.write("value.txt", "one");
    let compiler = Compiler::builder().root(dir.root()).build().unwrap();
    let report =
        |input: &str| compiler.document("sub/report.typ").data(&input).unwrap().docx();
    report("one").unwrap();
    dir.write("value.txt", "two");
    report("two").unwrap();
    dir.write("sub/check.typ", r#"#let check(expected) = assert.eq(expected, "three")"#);
    report("three").unwrap();
    dir.write("sub/report.typ", "#assert.eq(sys.inputs.data, 4)\nUpdated");
    let bytes = compiler.document("sub/report.typ").data(&4).unwrap().pdf().unwrap();
    assert!(bytes.starts_with(b"%PDF-"));
    fs::remove_file(dir.root().join("sub/report.typ")).unwrap();
    assert!(compiler.document("sub/report.typ").data(&4).unwrap().pdf().is_err());
}

#[test]
fn virtual_files_override_disk_files_without_modifying_them() {
    let dir = Project::new();
    dir.write(
        "main.typ",
        r#"#assert.eq(read("title.txt"), sys.inputs.data)
Report"#,
    );
    dir.write("title.txt", "disk");
    let mut compiler = Compiler::builder().root(dir.root()).build().unwrap();
    compiler.document("main.typ").data(&"disk").unwrap().docx().unwrap();
    compiler.add_file("title.txt", b"memory".to_vec()).unwrap();
    compiler.document("main.typ").data(&"memory").unwrap().docx().unwrap();
    assert_eq!(fs::read_to_string(dir.root().join("title.txt")).unwrap(), "disk");
}

#[test]
fn errors_identify_the_import_with_line_and_column() {
    let dir = Project::new();
    dir.write(
        "sub/report.typ",
        r#"#import "broken.typ": title
#title"#,
    );
    dir.write("sub/broken.typ", "// Imported code\n#let title = missing");
    let compiler = Compiler::builder().root(dir.root()).build().unwrap();
    let err = compiler.document("sub/report.typ").docx().unwrap_err().to_string();
    assert!(err.contains("sub/broken.typ:2:14:"), "{err}");
    assert!(err.contains("missing"), "{err}");
}

#[test]
fn lexical_path_escape_is_rejected_for_documents_and_imports() {
    let dir = Project::new();
    dir.write("outside.typ", "Outside");
    dir.write("root/report.typ", r#"#include "../outside.typ""#);
    let compiler = Compiler::builder().root(dir.root().join("root")).build().unwrap();
    assert!(compiler.document("../outside.typ").docx().is_err());
    assert!(compiler.document("report.typ").docx().is_err());
    assert!(compiler.source(r#"#read("../outside.typ")"#).docx().is_err());
}

#[cfg(unix)]
#[test]
fn symlink_targets_outside_the_root_are_rejected() {
    use std::os::unix::fs::symlink;

    let dir = Project::new();
    dir.write("outside/secret.typ", "Outside");
    dir.write("root/entry.typ", r#"#include "linked/secret.typ""#);
    let root = dir.root().join("root");
    symlink("../outside", root.join("linked")).unwrap();
    symlink("../outside/secret.typ", root.join("secret.typ")).unwrap();
    let compiler = Compiler::builder().root(&root).build().unwrap();
    assert!(compiler.document("secret.typ").docx().is_err());
    assert!(compiler.document("entry.typ").docx().is_err());
    assert!(compiler.source(r#"#read("linked/secret.typ")"#).docx().is_err());
}

#[test]
fn directory_validation_and_bundled_font_fallback() {
    let dir = Project::new();
    dir.write("fonts/bad.ttf", "not a font");
    for path in ["missing", "fonts/bad.ttf"] {
        assert!(Compiler::builder().root(dir.root().join(path)).build().is_err());
        assert!(Compiler::builder().font_dir(dir.root().join(path)).build().is_err());
    }
    let compiler = Compiler::builder()
        .system_fonts(false)
        .font_dir(dir.root().join("fonts"))
        .build()
        .unwrap();
    let report = compiler
        .source("#set text(font: \"Libertinus Serif\")\nHello")
        .compile(Format::Pdf)
        .unwrap();
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    assert!(report.bytes.starts_with(b"%PDF-"));
}

#[test]
fn batch_preserves_order_errors_and_named_inputs() {
    let compiler = Compiler::new();
    let report = compiler
        .source("#assert.eq(sys.inputs.locale, \"zh\")\n#sys.inputs.data")
        .input("locale", &"en")
        .unwrap()
        .input("locale", &"zh")
        .unwrap()
        .data(&"Orders")
        .unwrap();
    let outputs = typst_office::compile_batch(&[
        (report.clone(), Format::Pdf),
        (compiler.source("#missing"), Format::Docx),
        (report, Format::Docx),
    ]);
    assert_eq!(outputs.len(), 3);
    assert!(outputs[0].as_ref().unwrap().bytes.starts_with(b"%PDF-"));
    assert!(outputs[1].as_ref().unwrap_err().to_string().contains("missing"));
    assert!(outputs[2].as_ref().unwrap().bytes.starts_with(b"PK"));
}

#[test]
fn diagnostics_keep_structured_coordinates() {
    let compiler = Compiler::new();
    let errors = compiler
        .source("Header\n#missing")
        .compile_detailed(Format::Docx)
        .unwrap_err();
    assert_eq!(errors[0].file.as_deref(), Some("main.typ"));
    assert_eq!((errors[0].line, errors[0].column), (Some(2), Some(2)));
    assert!(errors[0].message.contains("missing"));
    let report = compiler
        .source(
            r#"#set text(font: "missing-xyz")
Hello"#,
        )
        .compile_detailed(Format::Pdf)
        .unwrap();
    assert!(!report.warnings.is_empty());
    assert_eq!(report.warnings[0].line, Some(1));
}

#[test]
fn explicit_font_directory_loads_valid_faces() {
    let dir = Project::new();
    fs::write(dir.root().join("family.ttf"), typst_assets::fonts().next().unwrap())
        .unwrap();
    let compiler = Compiler::builder().font_dir(dir.root()).build().unwrap();
    assert!(compiler.font_count() > Compiler::new().font_count());
}
