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
        let text = text.trim();
        if text.is_empty() {
            continue;
        }
        // Preserve the span fallback for generated output. Only refine a
        // fragment when its source has exactly one matching literal.
        let literal = source.text().get(range.clone()).and_then(|s| {
            let mut matches = s.match_indices(text);
            let (start, _) = matches.next()?;
            matches.next().is_none().then_some(range.start + start)
        });
        let Some((line, column)) =
            source.lines().byte_to_line_column(literal.unwrap_or(range.start))
        else {
            continue;
        };
        let mut entry = json!({
            "file": file,
            "line": line + 1,
            "column": column + 1,
            "text": &text[..text.floor_char_boundary(256)],
        });
        if let Some(start) = literal
            && let Some((line, column)) =
                source.lines().byte_to_line_column(start + text.len())
        {
            entry["endLine"] = json!(line + 1);
            entry["endColumn"] = json!(column + 1);
        }
        entries.push(entry);
    }
    Value::Array(entries)
}
