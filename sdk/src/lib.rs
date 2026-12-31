#![doc = include_str!("../README.md")]

mod space_discarding;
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

/// Reusable in-memory compiler. Only explicitly registered files are readable.
pub struct Compiler {
    library: LazyHash<Library>,
    fonts: Vec<Font>,
    book: LazyHash<FontBook>,
    files: HashMap<FileId, Bytes>,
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
    /// Load the bundled Typst fonts. No system font scan or package downloads.
    pub fn new() -> Self {
        let fonts: Vec<_> = typst_assets::fonts()
            .flat_map(|data| Font::iter(Bytes::new(data)))
            .collect();
        Self {
            library: LazyHash::new(Library::new([typst_pdf::FORMAT])),
            book: LazyHash::new(FontBook::from_fonts(&fonts)),
            fonts,
            files: HashMap::new(),
        }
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
        let world = MemoryWorld {
            compiler: self,
            source: Source::new(file_id("main.typ")?, text),
        };
        match format {
            Format::Docx => world.export(|doc| Warned {
                output: typst_docx::docx(doc),
                warnings: Default::default(),
            }),
            Format::Xlsx => world.export(|doc| Warned {
                output: typst_xlsx::xlsx(doc),
                warnings: Default::default(),
            }),
            Format::Pdf => world.export(|doc| typst_pdf::pdf(doc, &Default::default())),
        }
    }
}

struct MemoryWorld<'a> {
    compiler: &'a Compiler,
    source: Source,
}

impl MemoryWorld<'_> {
    fn diagnostic(&self, d: SourceDiagnostic) -> String {
        let mut message = d.message.to_string();
        if let Some(id) = d.span.id()
            && let Ok(source) = self.source(id)
            && let Some(range) = self.range(d.span)
            && let Some((row, col)) = source.lines().byte_to_line_column(range.start)
        {
            message = format!(
                "{}:{}:{}: {message}",
                id.vpath().get_without_slash(),
                row + 1,
                col + 1
            );
        }
        for hint in d.hints {
            message.push_str(&format!("\nhint: {}", hint.v));
        }
        message
    }

    fn export<T: Output>(
        &self,
        encode: impl FnOnce(&T) -> Warned<SourceResult<Vec<u8>>>,
    ) -> Result<Export, Error> {
        let Warned { output, mut warnings } = typst::compile::<T>(self);
        let bytes = output
            .and_then(|doc| {
                let result = encode(&doc);
                warnings.extend(result.warnings);
                result.output
            })
            .map_err(|errors| {
                Error(errors.into_iter().map(|d| self.diagnostic(d)).collect())
            })?;
        Ok(Export {
            bytes,
            warnings: warnings.into_iter().map(|d| self.diagnostic(d)).collect(),
        })
    }
}

impl World for MemoryWorld<'_> {
    fn library(&self) -> &LazyHash<Library> {
        &self.compiler.library
    }
    fn book(&self) -> &LazyHash<FontBook> {
        &self.compiler.book
    }
    fn main(&self) -> FileId {
        self.source.id()
    }
    fn source(&self, id: FileId) -> FileResult<Source> {
        if id == self.main() {
            return Ok(self.source.clone());
        }
        let file = self.file(id)?;
        let text =
            std::str::from_utf8(file.as_slice()).map_err(|_| FileError::InvalidUtf8)?;
        Ok(Source::new(id, text.trim_start_matches('\u{feff}')))
    }
    fn file(&self, id: FileId) -> FileResult<Bytes> {
        if id == self.main() {
            return Ok(Bytes::new(self.source.text().as_bytes().to_vec()));
        }
        self.compiler.files.get(&id).cloned().ok_or(FileError::AccessDenied)
    }
    fn font(&self, index: usize) -> Option<Font> {
        self.compiler.fonts.get(index).cloned()
    }
    fn today(&self, _: Option<Duration>) -> Option<Datetime> {
        None
    }
}
