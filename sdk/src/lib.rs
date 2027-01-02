#![doc = include_str!("../README.md")]

mod data;
mod fonts;
mod project;
mod space_discarding;

use cap_std::fs::Dir;
use project::Sources;
pub use project::{CompilerBuilder, Document, compile_batch};
use std::sync::Mutex;
use typst::foundations::Dict;
// The combined compiler modules retain upstream public APIs that are private here.
#[allow(dead_code, unused_imports)]
mod typst;
#[allow(dead_code, unused_imports)]
mod typst_docx;
#[allow(dead_code, unused_imports)]
mod typst_eval;
#[allow(dead_code, unused_imports)]
mod typst_html;
#[allow(dead_code, unused_imports)]
mod typst_layout;
#[allow(dead_code, unused_imports)]
mod typst_pdf;
#[allow(dead_code, unused_imports)]
mod typst_realize;
#[allow(dead_code, unused_imports)]
mod typst_render;
#[allow(dead_code, unused_imports)]
mod typst_svg;
#[allow(dead_code, unused_imports)]
mod typst_xlsx;

use std::collections::HashMap;
use std::fmt;

use typst::diag::{FileError, FileResult, SourceDiagnostic, SourceResult, Warned};
use typst::foundations::{Bytes, Datetime, Duration, Output};
use typst::syntax::{FileId, RootedPath, Source, VirtualPath, VirtualRoot};
use typst::text::{Font, FontBook};
use typst::utils::LazyHash;
use typst::{Library, LibraryExt, World, WorldExt};

/// A completed export and any nonfatal compiler messages.
#[derive(Debug)]
pub struct Export {
    pub bytes: Vec<u8>,
    pub warnings: Vec<String>,
}

/// A configuration error or one or more compiler diagnostics.
#[derive(Debug)]
pub struct Error(pub Vec<String>);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0.join("\n"))
    }
}

impl std::error::Error for Error {}

/// Output format for [Compiler::compile].
#[derive(Clone, Copy, Debug)]
pub enum Format {
    Docx,
    Xlsx,
    Pdf,
}

/// Reusable compiler. Local file access requires an explicit project root.
pub struct Compiler {
    library: LazyHash<Library>,
    fonts: Vec<Font>,
    book: LazyHash<FontBook>,
    files: HashMap<FileId, Bytes>,
    root: Option<Dir>,
    sources: Mutex<Sources>,
}

fn file_id(path: &str) -> Result<FileId, Error> {
    let path = VirtualPath::new(path).map_err(|e| Error(vec![e.to_string()]))?;
    Ok(FileId::new(RootedPath::new(VirtualRoot::Project, path)))
}

impl Default for Compiler {
    fn default() -> Self {
        Self::new()
    }
}

impl Compiler {
    /// Load the bundled fonts with no disk or system font access.
    pub fn new() -> Self {
        Self::builder()
            .build()
            .expect("default builder needs no external resources")
    }

    /// Configure a filesystem root and font discovery.
    pub fn builder() -> CompilerBuilder {
        CompilerBuilder::default()
    }

    /// Compile markup from memory as main.typ.
    pub fn source<'a>(&'a self, text: &'a str) -> Document<'a> {
        Document::new(self, Some(text), "main.typ")
    }

    /// Select an entry file in the virtual project or configured root.
    pub fn document<'a>(&'a self, path: &'a str) -> Document<'a> {
        Document::new(self, None, path)
    }

    /// Number of registered font faces, including bundled fonts.
    pub fn font_count(&self) -> usize {
        self.fonts.len()
    }

    /// Register all faces in a font or collection and return the face count.
    pub fn add_font(&mut self, data: Vec<u8>) -> Result<usize, Error> {
        let start = self.fonts.len();
        for font in Font::iter(Bytes::new(data)) {
            self.book.push(font.info().clone());
            self.fonts.push(font);
        }
        let count = self.fonts.len() - start;
        if count == 0 {
            return Err(Error(vec!["no valid font faces".into()]));
        }
        Ok(count)
    }

    /// Add or replace a virtual project file for imports, images or data.
    pub fn add_file(&mut self, path: &str, data: Vec<u8>) -> Result<(), Error> {
        let id = file_id(path)?;
        if id == file_id("main.typ")? || id.vpath().get_without_slash().is_empty() {
            return Err(Error(vec!["expected a file path other than main.typ".into()]));
        }
        self.files.insert(id, Bytes::new(data));
        Ok(())
    }

    /// Export a Word document. Use [Self::compile] to retain warnings.
    pub fn docx(&self, text: &str) -> Result<Vec<u8>, Error> {
        Ok(self.compile(text, Format::Docx)?.bytes)
    }

    /// Export a single excel.workbook.
    pub fn xlsx(&self, text: &str) -> Result<Vec<u8>, Error> {
        Ok(self.compile(text, Format::Xlsx)?.bytes)
    }

    /// Export a paged document.
    pub fn pdf(&self, text: &str) -> Result<Vec<u8>, Error> {
        Ok(self.compile(text, Format::Pdf)?.bytes)
    }

    /// Compile virtual main.typ and collect warnings from both compilation and encoding.
    pub fn compile(&self, text: &str, format: Format) -> Result<Export, Error> {
        self.source(text).compile(format)
    }

    fn read(&self, id: FileId) -> FileResult<Bytes> {
        if let Some(file) = self.files.get(&id) {
            return Ok(file.clone());
        }
        let root = self.root.as_ref().ok_or(FileError::AccessDenied)?;
        if !matches!(id.root(), VirtualRoot::Project) {
            return Err(FileError::AccessDenied);
        }
        let path = id.vpath().realize(std::path::Path::new(""))?;
        let bytes = root.read(&path).map_err(|e| FileError::from_io(e, &path))?;
        Ok(Bytes::new(bytes))
    }
}

struct MemoryWorld<'a> {
    compiler: &'a Compiler,
    library: &'a LazyHash<Library>,
    main: FileId,
    files: Mutex<HashMap<FileId, FileResult<Bytes>>>,
}

impl MemoryWorld<'_> {
    fn compile(&self, format: Format) -> Result<Report, Vec<Diagnostic>> {
        match format {
            Format::Docx => self.export(|doc| Warned {
                output: typst_docx::docx(doc),
                warnings: Default::default(),
            }),
            Format::Xlsx => self.export(|doc| Warned {
                output: typst_xlsx::xlsx(doc),
                warnings: Default::default(),
            }),
            Format::Pdf => self.export(|doc| typst_pdf::pdf(doc, &Default::default())),
        }
    }
}

/// Compiler message with one-based source coordinates when available.
#[derive(Debug, Clone)]
pub struct Diagnostic {
    pub message: String,
    pub file: Option<String>,
    pub line: Option<usize>,
    pub column: Option<usize>,
    pub hints: Vec<String>,
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(file) = &self.file {
            write!(f, "{file}")?;
            if let (Some(line), Some(column)) = (self.line, self.column) {
                write!(f, ":{line}:{column}")?;
            }
            write!(f, ": ")?;
        }
        f.write_str(&self.message)?;
        for hint in &self.hints {
            write!(f, "\nhint: {hint}")?;
        }
        Ok(())
    }
}

/// Output with structured warnings from compilation and encoding.
#[derive(Debug)]
pub struct Report {
    pub bytes: Vec<u8>,
    pub warnings: Vec<Diagnostic>,
}

impl MemoryWorld<'_> {
    fn diagnostic(&self, d: SourceDiagnostic) -> Diagnostic {
        let id = d.span.id();
        let position = id.and_then(|id| {
            let source = self.source(id).ok()?;
            source.lines().byte_to_line_column(self.range(d.span)?.start)
        });
        Diagnostic {
            message: d.message.to_string(),
            file: id.map(|id| id.vpath().get_without_slash().to_owned()),
            line: position.map(|p| p.0 + 1),
            column: position.map(|p| p.1 + 1),
            hints: d.hints.into_iter().map(|h| h.v.to_string()).collect(),
        }
    }

    fn export<T: Output>(
        &self,
        encode: impl FnOnce(&T) -> Warned<SourceResult<Vec<u8>>>,
    ) -> Result<Report, Vec<Diagnostic>> {
        let Warned { output, mut warnings } = typst::compile::<T>(self);
        let bytes = output
            .and_then(|doc| {
                let result = encode(&doc);
                warnings.extend(result.warnings);
                result.output
            })
            .map_err(|errors| {
                errors.into_iter().map(|d| self.diagnostic(d)).collect::<Vec<_>>()
            })?;
        Ok(Report {
            bytes,
            warnings: warnings.into_iter().map(|d| self.diagnostic(d)).collect(),
        })
    }
}

impl World for MemoryWorld<'_> {
    fn library(&self) -> &LazyHash<Library> {
        self.library
    }
    fn book(&self) -> &LazyHash<FontBook> {
        &self.compiler.book
    }
    fn main(&self) -> FileId {
        self.main
    }
    fn source(&self, id: FileId) -> FileResult<Source> {
        let bytes = self.file(id)?;
        let text =
            std::str::from_utf8(bytes.as_slice()).map_err(|_| FileError::InvalidUtf8)?;
        Ok(self.compiler.parse(id, text.strip_prefix('\u{feff}').unwrap_or(text)))
    }
    fn file(&self, id: FileId) -> FileResult<Bytes> {
        self.files
            .lock()
            .unwrap()
            .entry(id)
            .or_insert_with(|| self.compiler.read(id))
            .clone()
    }
    fn font(&self, index: usize) -> Option<Font> {
        self.compiler.fonts.get(index).cloned()
    }
    fn today(&self, _: Option<Duration>) -> Option<Datetime> {
        None
    }
}
