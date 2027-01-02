//! Font discovery for the in-memory compiler.

use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;

use typst_library::foundations::Bytes;
use typst_library::text::Font;

use crate::Error;

pub(super) fn load(system: bool, dirs: &[PathBuf]) -> Result<Vec<Font>, Error> {
    let mut db = fontdb::Database::new();
    // Earlier faces win ties in Typst's font book. Keep caller-specified
    // directories in order, ahead of system and bundled fonts.
    for dir in dirs {
        // fontdb silently skips unreadable directories, even at the root.
        fs::read_dir(dir).map_err(|err| {
            Error(vec![format!("cannot read font directory {}: {err}", dir.display())])
        })?;
        db.load_fonts_dir(dir);
    }
    if system {
        db.load_system_fonts();
    }

    let mut fonts = Vec::new();
    let mut seen = HashSet::new();
    for face in db.faces() {
        // Directory scans produce file-backed faces. Read each collection
        // once, sharing its owned byte buffer across all its faces.
        let fontdb::Source::File(path) = &face.source else { continue };
        if seen.insert(fs::canonicalize(path).unwrap_or_else(|_| path.clone()))
            && let Ok(data) = fs::read(path)
        {
            fonts.extend(Font::iter(Bytes::new(data)));
        }
    }
    for data in typst_assets::fonts() {
        fonts.extend(Font::iter(Bytes::new(data)));
    }
    Ok(fonts)
}
