use typst_office::{Compiler, Format};

#[test]
fn export_all_formats() {
    let compiler = Compiler::new();
    let word = compiler.compile(include_str!("columns.typ"), Format::Docx).unwrap();
    assert!(word.warnings.is_empty(), "{:?}", word.warnings);
    assert!(word.bytes.starts_with(b"PK"));
    assert!(compiler.xlsx(include_str!("matrix.typ")).unwrap().starts_with(b"PK"));
    assert!(compiler.pdf("= Heading\nHello").unwrap().starts_with(b"%PDF-"));
}

#[test]
fn files_are_virtual_and_scoped_to_the_compiler() {
    let mut compiler = Compiler::new();
    let source = r#"#import "lib/title.typ": title
= #title"#;
    assert!(compiler.docx(source).is_err());
    compiler
        .add_file("lib/title.typ", br#"#let title = "Hello""#.to_vec())
        .unwrap();
    let first = compiler.docx(source).unwrap();
    compiler
        .add_file("lib/title.typ", br#"#let title = "Updated""#.to_vec())
        .unwrap();
    assert_ne!(compiler.docx(source).unwrap(), first);
    assert!(Compiler::new().docx(source).is_err());
    assert!(compiler.add_file("main.typ", vec![]).is_err());
    assert!(compiler.add_file("../out", vec![]).is_err());
    assert!(compiler.add_font(vec![0; 4]).is_err());
}

#[test]
fn errors_have_context_and_warnings_are_available() {
    let compiler = Compiler::new();
    let err = compiler.docx("= Title\n#missing").unwrap_err().to_string();
    assert!(err.contains("main.typ:2:"), "{err}");
    assert!(compiler.xlsx("ordinary text").is_err());
    let report = compiler
        .compile(
            r#"#set text(font: "missing-xyz")
Hello"#,
            Format::Pdf,
        )
        .unwrap();
    assert!(!report.warnings.is_empty());
}
