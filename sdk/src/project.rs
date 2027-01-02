//! Per-request inputs and project access. A compiler owns no ambient filesystem access.
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use rayon::prelude::*;
use serde::Serialize;

use super::*;

/// Opt-in access to project files and installed fonts.
#[derive(Default)]
pub struct CompilerBuilder {
    root: Option<PathBuf>,
    dirs: Vec<PathBuf>,
    system: bool,
}

impl CompilerBuilder {
    /// Open this directory as the root for document entry points and imports.
    pub fn root(mut self, path: impl Into<PathBuf>) -> Self {
        self.root = Some(path.into());
        self
    }

    /// Prefer fonts in these directories, in registration order.
    pub fn font_dir(mut self, path: impl Into<PathBuf>) -> Self {
        self.dirs.push(path.into());
        self
    }

    /// Include installed fonts after explicitly configured directories.
    pub fn system_fonts(mut self, enabled: bool) -> Self {
        self.system = enabled;
        self
    }

    /// Open the optional root and index fonts once.
    pub fn build(self) -> Result<Compiler, Error> {
        let root = self
            .root
            .map(|path| {
                Dir::open_ambient_dir(&path, cap_std::ambient_authority()).map_err(|e| {
                    Error(vec![format!(
                        "cannot open project directory {}: {e}",
                        path.display()
                    )])
                })
            })
            .transpose()?;
        let fonts = fonts::load(self.system, &self.dirs)?;
        Ok(Compiler {
            library: LazyHash::new(Library::new([typst_pdf::FORMAT])),
            book: LazyHash::new(FontBook::from_fonts(&fonts)),
            fonts,
            files: HashMap::new(),
            root,
            sources: Mutex::default(),
        })
    }
}

/// Cache only exact source matches. Disk bytes are refreshed for every export.
#[derive(Default)]
pub(super) struct Sources {
    entries: HashMap<FileId, Source>,
    bytes: usize,
}

impl Compiler {
    pub(super) fn parse(&self, id: FileId, text: &str) -> Source {
        const MAX_BYTES: usize = 4 * 1024 * 1024;
        if let Some(source) = self.sources.lock().unwrap().entries.get(&id)
            && source.text() == text
        {
            return source.clone();
        }
        let source = Source::new(id, text);
        if text.len() <= MAX_BYTES {
            let mut cache = self.sources.lock().unwrap();
            if let Some(previous) = cache.entries.remove(&id) {
                cache.bytes -= previous.text().len();
            }
            if cache.entries.len() >= 64 || cache.bytes + text.len() > MAX_BYTES {
                cache.entries.clear();
                cache.bytes = 0;
            }
            cache.bytes += text.len();
            cache.entries.insert(id, source.clone());
        }
        source
    }
}

/// A reusable request. Inputs belong to this request alone.
#[derive(Clone)]
pub struct Document<'a> {
    compiler: &'a Compiler,
    text: Option<&'a str>,
    path: &'a str,
    inputs: Dict,
}

impl<'a> Document<'a> {
    pub(super) fn new(
        compiler: &'a Compiler,
        text: Option<&'a str>,
        path: &'a str,
    ) -> Self {
        Self { compiler, text, path, inputs: Dict::new() }
    }

    /// Bind a Serde value to sys.inputs.data without evaluating it as markup.
    pub fn data<T: Serialize + ?Sized>(self, value: &T) -> Result<Self, Error> {
        self.input("data", value)
    }

    /// Bind a named sys.inputs value. The last binding of a name wins.
    pub fn input<T: Serialize + ?Sized>(
        mut self,
        name: &str,
        value: &T,
    ) -> Result<Self, Error> {
        self.inputs.insert(name.into(), data::value(value)?);
        Ok(self)
    }

    /// Generate a Word document.
    pub fn docx(&self) -> Result<Vec<u8>, Error> {
        Ok(self.compile(Format::Docx)?.bytes)
    }

    /// Generate an Excel workbook.
    pub fn xlsx(&self) -> Result<Vec<u8>, Error> {
        Ok(self.compile(Format::Xlsx)?.bytes)
    }

    /// Generate a PDF document.
    pub fn pdf(&self) -> Result<Vec<u8>, Error> {
        Ok(self.compile(Format::Pdf)?.bytes)
    }

    /// Compile and collect printable warnings.
    pub fn compile(&self, format: Format) -> Result<Export, Error> {
        let messages =
            |items: Vec<Diagnostic>| items.iter().map(ToString::to_string).collect();
        self.compile_detailed(format)
            .map(|r| Export { bytes: r.bytes, warnings: messages(r.warnings) })
            .map_err(|e| Error(messages(e)))
    }

    /// Compile with separate locations, messages and hints.
    pub fn compile_detailed(&self, format: Format) -> Result<Report, Vec<Diagnostic>> {
        let error = |message: String| {
            vec![Diagnostic {
                message,
                file: Some(self.path.to_owned()),
                line: None,
                column: None,
                hints: vec![],
            }]
        };
        let main = file_id(self.path).map_err(|e| error(e.to_string()))?;
        let bytes = match self.text {
            Some(text) => Bytes::new(text.as_bytes().to_vec()),
            None => self.compiler.read(main).map_err(|e| error(e.to_string()))?,
        };
        let bound;
        let library = if self.inputs.is_empty() {
            &self.compiler.library
        } else {
            bound = LazyHash::new(
                Library::builder([typst_pdf::FORMAT])
                    .with_inputs(self.inputs.clone())
                    .build(),
            );
            &bound
        };
        let world = MemoryWorld {
            compiler: self.compiler,
            library,
            main,
            files: Mutex::new(HashMap::from([(main, Ok(bytes))])),
        };
        let result = world.compile(format);
        // Periodically age Typst's process-wide memoized computations.
        static COMPILES: AtomicUsize = AtomicUsize::new(0);
        if COMPILES.fetch_add(1, Ordering::Relaxed) % 16 == 15 {
            comemo::evict(3);
        }
        result
    }
}

/// Compile independent requests in parallel, preserving input order and individual errors.
pub fn compile_batch(jobs: &[(Document<'_>, Format)]) -> Vec<Result<Export, Error>> {
    jobs.par_iter().map(|(doc, format)| doc.compile(*format)).collect()
}
