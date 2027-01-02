//! A persistent Typst world with per-session source overlays.
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::SystemTime;

use typst::diag::{FileError, FileResult, PackageError};
use typst::foundations::{Bytes, Datetime, Duration};
use typst::syntax::{FileId, RootedPath, Source, VirtualPath, VirtualRoot};
use typst::text::{Font, FontBook};
use typst::utils::LazyHash;
use typst::{Library, LibraryExt, World};
use typst_kit::datetime::Time;
use typst_kit::files::{FileLoader, FileStore, FsRoot};
use typst_kit::fonts::{self, FontStore};
use typst_kit::packages::FsPackages;

static FONTS: LazyLock<FontStore> = LazyLock::new(|| {
    let mut store = FontStore::new();
    store.extend(fonts::system());
    store.extend(fonts::embedded());
    store
});

type Stamp = Option<(SystemTime, u64)>;

fn stamp(path: &Path) -> Stamp {
    let meta = path.metadata().ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

#[derive(Default)]
struct Inputs {
    project: Option<FsRoot>,
    overlays: HashMap<FileId, Bytes>,
    accessed: Mutex<HashMap<PathBuf, Stamp>>,
}

impl FileLoader for Inputs {
    fn load(&self, id: FileId) -> FileResult<Bytes> {
        if let Some(bytes) = self.overlays.get(&id) {
            return Ok(bytes.clone());
        }
        let project = self
            .project
            .as_ref()
            .ok_or_else(|| FileError::NotFound(id.vpath().get_without_slash().into()))?;
        // Embedded preview does not initiate network requests for missing packages.
        let root = match id.root() {
            VirtualRoot::Project => project.clone(),
            VirtualRoot::Package(spec) => {
                let package = [FsPackages::system_data(), FsPackages::system_cache()]
                    .into_iter()
                    .flatten()
                    .find_map(|packages| packages.obtain(spec))
                    .ok_or_else(|| PackageError::NotFound(spec.clone()))?;
                FsRoot::new(
                    package
                        .path()
                        .canonicalize()
                        .map_err(|e| FileError::from_io(e, package.path()))?,
                )
            }
        };
        let path = root.resolve(id.vpath())?;
        // Record missing inputs too, so creating a file can fix a failed build.
        // Sampling before reading also catches edits during compilation.
        self.accessed.lock().unwrap().insert(path.clone(), stamp(&path));
        let canonical = path.canonicalize().map_err(|e| FileError::from_io(e, &path))?;
        if !canonical.starts_with(root.path()) || !canonical.is_file() {
            return Err(FileError::AccessDenied);
        }
        std::fs::read(&canonical)
            .map(Bytes::new)
            .map_err(|e| FileError::from_io(e, &path))
    }
}

/// A source project whose parsed files survive across compilations.
pub struct Session {
    main: FileId,
    library: LazyHash<Library>,
    files: FileStore<Inputs>,
    now: Time,
    dirty: bool,
}

fn project_id(file: &str) -> Result<FileId, String> {
    let path = VirtualPath::new(file).map_err(|e| e.to_string())?;
    if file.is_empty() || path.get_without_slash() != file {
        return Err(format!("expected a normalized project-relative path: {file}"));
    }
    Ok(RootedPath::new(VirtualRoot::Project, path).intern())
}

impl Session {
    /// Open a file with its containing directory as the project root.
    pub fn new(path: &Path) -> Result<Self, String> {
        let path = path.canonicalize().map_err(|e| format!("{}: {e}", path.display()))?;
        if !path.is_file() {
            return Err(format!("{} is not a file", path.display()));
        }
        let main =
            path.file_name().and_then(|s| s.to_str()).ok_or("invalid file name")?;
        let root = path.parent().ok_or("missing parent directory")?;
        Self::create(main, Some(FsRoot::new(root.to_owned())))
    }

    /// Start an in-memory project with the given virtual entry path.
    /// Supply its text and imports with [Self::update_source] before compiling.
    pub fn memory(main: &str) -> Result<Self, String> {
        Self::create(main, None)
    }

    fn create(main: &str, project: Option<FsRoot>) -> Result<Self, String> {
        Ok(Self {
            main: project_id(main)?,
            library: LazyHash::new(
                Library::builder([
                    typst_html::FORMAT,
                    typst_pdf::FORMAT,
                    typst_svg::FORMAT,
                    typst_render::FORMAT,
                ])
                .build(),
            ),
            files: FileStore::new(Inputs { project, ..Inputs::default() }),
            now: Time::system(),
            dirty: true,
        })
    }

    /// Replace one project-relative source in memory without writing to disk.
    pub fn update_source(&mut self, file: &str, text: &str) -> Result<(), String> {
        let id = project_id(file)?;
        let overlays = &mut self.files.loader_mut().overlays;
        if overlays.get(&id).is_none_or(|old| old.as_slice() != text.as_bytes()) {
            overlays.insert(id, Bytes::from_string(text.to_owned()));
            self.dirty = true;
        }
        Ok(())
    }

    /// Remove an in-memory override and resume reading that path from the project.
    pub fn clear_source(&mut self, file: &str) -> Result<(), String> {
        let id = project_id(file)?;
        self.dirty |= self.files.loader_mut().overlays.remove(&id).is_some();
        Ok(())
    }

    /// Whether any input referenced by the last attempt has changed.
    pub fn changed(&self) -> bool {
        self.dirty
            || self
                .files
                .loader()
                .accessed
                .lock()
                .unwrap()
                .iter()
                .any(|(path, old)| stamp(path) != *old)
    }

    pub(super) fn begin(&mut self) {
        // FileStore::reset keeps parsed sources for Typst's incremental reparser.
        self.files.reset();
        self.files.loader_mut().accessed.get_mut().unwrap().clear();
        self.now.reset();
        self.dirty = false;
    }
}

impl World for Session {
    fn library(&self) -> &LazyHash<Library> {
        &self.library
    }
    fn book(&self) -> &LazyHash<FontBook> {
        FONTS.book()
    }
    fn main(&self) -> FileId {
        self.main
    }
    fn source(&self, id: FileId) -> FileResult<Source> {
        self.files.source(id)
    }
    fn file(&self, id: FileId) -> FileResult<Bytes> {
        self.files.file(id)
    }
    fn font(&self, index: usize) -> Option<Font> {
        FONTS.font(index)
    }
    fn today(&self, offset: Option<Duration>) -> Option<Datetime> {
        self.now.today(offset)
    }
}
