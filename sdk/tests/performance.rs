//! Run on an otherwise idle machine with
//! `cargo test --release -p typst-office --test performance -- --ignored --nocapture --test-threads=1`.
//! Elapsed times include binding and export, but exclude output validation.

use std::collections::BTreeMap;
use std::io::{Cursor, Read};
use std::thread;
use std::time::Instant;

use roxmltree::Document;
use typst_office::{Compiler, Error};
use zip::ZipArchive;

const REPORT: &str = "= Report\nReference: #sys.inputs.data.id";
const SHEET: &str =
    r#"#excel.workbook(excel.sheet("Report", excel.row(sys.inputs.data.id)))"#;
const BATCH: &str = r#"#excel.workbook(excel.sheet(
    "Items",
    ..sys.inputs.data.rows.map(row => excel.row(..row)),
))"#;

fn part(bytes: &[u8], name: &str) -> String {
    let mut zip = ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut xml = String::new();
    zip.by_name(name).unwrap().read_to_string(&mut xml).unwrap();
    xml
}

fn rows<'a>(doc: &'a Document<'_>) -> impl Iterator<Item = Vec<i64>> + 'a {
    doc.descendants().filter(|n| n.has_tag_name("row")).map(|row| {
        row.descendants()
            .filter(|n| n.has_tag_name("v"))
            .map(|v| v.text().unwrap().parse().unwrap())
            .collect()
    })
}

struct Outputs {
    id: i64,
    word: Vec<u8>,
    excel: Vec<u8>,
    pdf: Vec<u8>,
}

impl Outputs {
    fn generate(compiler: &Compiler, id: i64) -> Result<Self, Error> {
        let data = BTreeMap::from([("id", id)]);
        Ok(Self {
            id,
            word: compiler.source(REPORT).data(&data)?.docx()?,
            excel: compiler.source(SHEET).data(&data)?.xlsx()?,
            pdf: compiler.source(REPORT).data(&data)?.pdf()?,
        })
    }

    fn check(&self) {
        let word = part(&self.word, "word/document.xml");
        let text: String = Document::parse(&word)
            .unwrap()
            .descendants()
            .filter(|n| n.has_tag_name("t"))
            .filter_map(|n| n.text())
            .collect();
        assert_eq!(text, format!("ReportReference: {}", self.id));

        let excel = part(&self.excel, "xl/worksheets/sheet1.xml");
        let sheet = Document::parse(&excel).unwrap();
        assert!(rows(&sheet).eq([vec![self.id]]));

        assert!(self.pdf.starts_with(b"%PDF-"));
        assert!(self.pdf.trim_ascii_end().ends_with(b"%%EOF"));
    }
}

fn run_batch(workers: usize) -> Result<(), Error> {
    const COUNT: usize = 24;
    let start = Instant::now();
    let compiler = Compiler::new();
    let init = start.elapsed();

    // Each worker shares the compiler but binds distinct input values. Check
    // every result outside the timed region to catch stale or mixed-up inputs.
    let start = Instant::now();
    let batches = thread::scope(|scope| {
        let compiler = &compiler;
        let threads: Vec<_> = (0..workers)
            .map(|offset| {
                scope.spawn(move || {
                    (offset..COUNT)
                        .step_by(workers)
                        .map(|i| Outputs::generate(compiler, 1000 + i as i64))
                        .collect::<Result<Vec<_>, _>>()
                })
            })
            .collect();
        threads
            .into_iter()
            .map(|t| t.join().unwrap())
            .collect::<Result<Vec<_>, _>>()
    })?;
    let elapsed = start.elapsed();
    let results: Vec<_> = batches.into_iter().flatten().collect();
    assert_eq!(results.len(), COUNT);
    for result in results {
        result.check();
    }
    eprintln!(
        "workers={workers}, compiler_init={init:?}, {COUNT} DOCX + {COUNT} XLSX + {COUNT} PDF: {elapsed:?}"
    );
    Ok(())
}

#[test]
#[ignore = "manual performance measurement"]
fn repeated_exports() -> Result<(), Error> {
    run_batch(1)
}

#[test]
#[ignore = "manual performance measurement"]
fn concurrent_exports() -> Result<(), Error> {
    run_batch(4)
}

#[test]
#[ignore = "manual performance measurement"]
fn ten_thousand_rows() -> Result<(), Error> {
    let compiler = Compiler::new();
    let input: Vec<_> = (1_i64..=10_000).map(|i| [i, 2 * i, 3 * i]).collect();
    let data = BTreeMap::from([("rows", input)]);
    let start = Instant::now();
    let bytes = compiler.source(BATCH).data(&data)?.xlsx()?;
    let elapsed = start.elapsed();
    let xml = part(&bytes, "xl/worksheets/sheet1.xml");
    let sheet = Document::parse(&xml).unwrap();
    let mut actual = rows(&sheet);
    for expected in &data["rows"] {
        let record = actual.next().expect("missing worksheet row");
        assert_eq!(record.as_slice(), expected.as_slice());
    }
    assert!(actual.next().is_none());
    eprintln!("10,000 XLSX rows, 30,000 cells: {elapsed:?}, {} bytes", bytes.len());
    Ok(())
}
