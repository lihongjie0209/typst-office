//! Source anchors for text that the DOCX reader paginates in the browser.

use std::collections::HashMap;

use serde_json::{Value, json};
use typst::syntax::VirtualRoot;
use typst::{World, WorldExt};
use typst_docx::DocxDocument;

pub(crate) fn locations(world: &dyn World, document: &DocxDocument) -> Value {
    let mut sources = HashMap::new();
    let mut entries = vec![];
    for (text, span) in document.preview_text(20_000) {
        let Some(id) = span.id() else { continue };
        let Some((file, source)) = sources.entry(id).or_insert_with(|| {
            // Synthetic inputs such as stdin have a unique, non-interned ID.
            let path = id.get();
            if path.root() != &VirtualRoot::Project || path.clone().intern() != id {
                return None;
            }
            Some((path.vpath().get_without_slash(), world.source(id).ok()?))
        }) else {
            continue;
        };
        let Some(range) = world.range(span) else { continue };
        let Some((line, column)) = source.lines().byte_to_line_column(range.start) else {
            continue;
        };
        let text = text.trim();
        entries.push(json!({
            "file": file,
            "line": line + 1,
            "column": column + 1,
            "text": &text[..text.floor_char_boundary(256)],
        }));
    }
    Value::Array(entries)
}
