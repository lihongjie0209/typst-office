//! Reusable Typst compilation sessions for a local read-only viewer.
#[path = "../../crates/typst-cli/src/preview_doc.rs"]
mod preview_doc;
#[path = "../../crates/typst-cli/src/preview_pdf.rs"]
mod preview_pdf;
#[path = "../../crates/typst-cli/src/preview_sheet.rs"]
mod preview_sheet;
mod world;

use serde_json::{Value, json};
use typst::diag::{SourceDiagnostic, SourceResult, Warned};
use typst::syntax::{RootedPath, VirtualPath, VirtualRoot};
use typst::{World, WorldExt};
use typst_layout::PagedDocument;
pub use world::Session;

/// A single coherent compilation. Native mode returns pages without encoding PDF.
pub struct Output {
    pub bytes: Vec<u8>,
    pub map: Value,
    pub document: Option<PagedDocument>,
    pub warnings: Vec<String>,
}

impl Session {
    /// Compile the current snapshot as `pdf`, `native`, `docx`, or `xlsx`.
    /// A failed compilation still updates the list of dependencies being watched.
    pub fn compile(&mut self, format: &str) -> Result<Output, String> {
        if !matches!(format, "pdf" | "native" | "docx" | "xlsx") {
            return Err(format!("unknown preview format: {format}"));
        }
        self.begin();
        let result = self.compile_snapshot(format);
        comemo::evict(10);
        result
    }

    fn compile_snapshot(&self, format: &str) -> Result<Output, String> {
        let mut warnings = vec![];
        let mut pages = vec![];
        let (bytes, locations, document) = match format {
            "docx" => {
                let doc = self.unpack(typst::compile(self), &mut warnings)?;
                let bytes = self.checked(typst_docx::docx(&doc))?;
                (bytes, preview_doc::locations(self, &doc), None)
            }
            "xlsx" => {
                let doc = self.unpack(typst::compile(self), &mut warnings)?;
                let bytes = self.checked(typst_xlsx::xlsx(&doc))?;
                (bytes, preview_sheet::locations(self, &doc), None)
            }
            _ => {
                let doc: PagedDocument =
                    self.unpack(typst::compile(self), &mut warnings)?;
                let bytes = if format == "pdf" {
                    self.unpack(typst_pdf::pdf(&doc, &Default::default()), &mut warnings)?
                } else {
                    vec![]
                };
                pages = doc
                    .pages()
                    .iter()
                    .map(|page| format!("{:032x}", typst::utils::hash128(page)))
                    .collect();
                (bytes, preview_pdf::locations(self, &doc), Some(doc))
            }
        };
        let files = self.source_files(&locations);
        let map = json!({"files": files, "locations": locations, "pages": pages});
        Ok(Output { bytes, map, document, warnings })
    }

    fn unpack<T>(
        &self,
        result: Warned<SourceResult<T>>,
        warnings: &mut Vec<String>,
    ) -> Result<T, String> {
        warnings.extend(result.warnings.iter().map(|d| self.describe(d)));
        self.checked(result.output)
    }

    fn checked<T>(&self, result: SourceResult<T>) -> Result<T, String> {
        result.map_err(|errors| {
            errors.iter().map(|d| self.describe(d)).collect::<Vec<_>>().join("\n")
        })
    }

    fn describe(&self, diagnostic: &SourceDiagnostic) -> String {
        let mut message = String::new();
        if let Some(id) = diagnostic.span.id() {
            message.push_str(id.vpath().get_without_slash());
            if let Ok(source) = self.source(id)
                && let Some(range) = self.range(diagnostic.span)
                && let Some((line, column)) =
                    source.lines().byte_to_line_column(range.start)
            {
                message.push_str(&format!(":{}:{}", line + 1, column + 1));
            }
            message.push_str(": ");
        }
        message.push_str(&diagnostic.message);
        for hint in diagnostic.hints.iter() {
            message.push_str("\nhint: ");
            message.push_str(&hint.v);
        }
        message
    }

    // Keep the same exposure boundary and sizes as the CLI preview sidecar.
    fn source_files(&self, locations: &Value) -> Vec<Value> {
        let mut files = vec![];
        let mut seen = std::collections::HashSet::new();
        let mut remaining = 4 * 1024 * 1024usize;
        let id = self.main();
        let main = id.vpath().get_without_slash();
        let names = locations
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|loc| loc["file"].as_str());
        for file in std::iter::once(main).chain(names) {
            if files.len() >= 128 {
                break;
            }
            if !file.ends_with(".typ") || !seen.insert(file) {
                continue;
            }
            let Ok(path) = VirtualPath::new(file) else { continue };
            let id = RootedPath::new(VirtualRoot::Project, path).intern();
            let Ok(source) = self.source(id) else { continue };
            let Some(left) = remaining.checked_sub(source.text().len()) else { continue };
            remaining = left;
            files.push(json!({"file":file,"text":source.text()}));
        }
        files
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn overlays_and_native_pages() {
        let mut session = Session::memory("main.typ").unwrap();
        assert!(session.update_source("../outside.typ", "secret").is_err());
        session.update_source("main.typ", "#include \"body.typ\"").unwrap();
        session
            .update_source("body.typ", "First\n#pagebreak()\nSecond")
            .unwrap();
        let native = session.compile("native").unwrap();
        assert!(native.bytes.is_empty());
        assert_eq!(native.document.unwrap().pages().len(), 2);
        assert_eq!(native.map["files"][1]["file"], "body.typ");
        assert!(!session.changed());
        session
            .update_source("body.typ", "First\n#pagebreak()\nChanged")
            .unwrap();
        assert!(session.changed());
        let pdf = session.compile("pdf").unwrap();
        assert!(pdf.bytes.starts_with(b"%PDF"));
        assert_eq!(native.map["pages"][0], pdf.map["pages"][0]);
        assert_ne!(native.map["pages"][1], pdf.map["pages"][1]);
        let word = session.compile("docx").unwrap();
        assert!(word.bytes.starts_with(b"PK"));
        assert!(
            word.map["locations"]
                .as_array()
                .unwrap()
                .iter()
                .any(|loc| loc["text"] == "Changed")
        );
        session
            .update_source(
                "main.typ",
                r#"#excel.workbook(excel.sheet("Data",excel.row(42)))"#,
            )
            .unwrap();
        let book = session.compile("xlsx").unwrap();
        assert!(book.bytes.starts_with(b"PK"));
        assert_eq!(book.map["locations"][0]["row"], 1);
    }

    #[test]
    fn disk_changes_missing_files_and_diagnostics() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("main.typ");
        let body = dir.path().join("body.typ");
        fs::write(&path, "#include \"body.typ\"").unwrap();
        let mut session = Session::new(&path).unwrap();
        assert!(session.compile("docx").is_err());
        assert!(!session.changed());
        fs::write(&body, "text\n#undefinedFunction()").unwrap();
        assert!(session.changed());
        let err = session.compile("docx").err().unwrap();
        assert!(
            err.contains("body.typ:2:") && err.contains("undefinedFunction"),
            "{err}"
        );
        session.update_source("body.typ", "fixed").unwrap();
        assert!(session.compile("docx").is_ok());
        fs::write(&body, "saved elsewhere").unwrap();
        assert!(!session.changed());
        session.clear_source("body.typ").unwrap();
        assert_eq!(
            session.compile("docx").unwrap().map["files"][1]["text"],
            "saved elsewhere"
        );
        fs::remove_file(body).unwrap();
        assert!(session.changed());
    }
}
