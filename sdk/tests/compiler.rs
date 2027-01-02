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

#[test]
fn section_numbers_and_excel_drawings() {
    let mut compiler = Compiler::new();
    let png = vec![
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0,
        0, 1, 1, 0, 0, 0, 0, 55, 110, 249, 36, 0, 0, 0, 10, 73, 68, 65, 84, 8, 215, 99,
        104, 0, 0, 0, 130, 0, 129, 221, 67, 106, 244, 0, 0, 0, 0, 73, 69, 78, 68, 174,
        66, 96, 130,
    ];
    compiler.add_file("mark.png", png.clone()).unwrap();
    let doc = compiler.docx(include_str!("chapters.typ")).unwrap();
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(doc)).unwrap();
    let xml =
        std::io::read_to_string(archive.by_name("word/document.xml").unwrap()).unwrap();
    assert!(xml.contains("lowerRoman") && xml.contains("continuous"));
    let book = compiler.xlsx(include_str!("overview.typ")).unwrap();
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(book)).unwrap();
    for path in [
        "xl/pivotTables/pivotTable1.xml",
        "xl/charts/chart1.xml",
        "xl/drawings/drawing1.xml",
    ] {
        assert!(archive.by_name(path).is_ok(), "{path}");
    }
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(
        &mut archive.by_name("xl/media/image1.png").unwrap(),
        &mut bytes,
    )
    .unwrap();
    assert_eq!(bytes, png);
}
