//! Word caption sequences and their numeric bookmark ranges.

use std::collections::HashMap;

use typst_library::introspection::Location;

use super::{Body, Node, RunStyle, run};

#[derive(Default)]
pub(super) struct Captions {
    /// Whether a caption's bookmark has already been emitted.
    targets: HashMap<Location, bool>,
    previous: [i32; 2],
}

impl Captions {
    /// Resolve forward references before writing either fields or point bookmarks.
    pub(super) fn collect(nodes: &[Node]) -> Self {
        let mut captions = Self::default();
        let mut pending = vec![nodes];
        while let Some(nodes) = pending.pop() {
            for node in nodes {
                match node {
                    Node::CaptionNumber { dest, .. } => {
                        captions.targets.insert(*dest, false);
                    }
                    Node::Paragraph { body, .. }
                    | Node::InternalLink { body, .. }
                    | Node::Link { body, .. } => pending.push(body),
                    Node::Table { rows, .. } => {
                        pending.extend(
                            rows.iter().flatten().map(|cell| cell.body.as_slice()),
                        );
                    }
                    Node::List { items, .. } => {
                        pending.extend(items.iter().map(Vec::as_slice));
                    }
                    _ => {}
                }
            }
        }
        captions
    }

    pub(super) fn contains(&self, dest: Location) -> bool {
        self.targets.contains_key(&dest)
    }
}

impl Body {
    pub(super) fn caption_number(
        &mut self,
        dest: Location,
        table: bool,
        value: i32,
        style: &RunStyle,
    ) {
        let text = value.to_string();
        // A show rule can repeat a caption. Only its first occurrence owns
        // the bookmark and advances the sequence.
        if self.captions.targets.insert(dest, true) == Some(true) {
            run(&mut self.doc, &text, style, false);
            return;
        }
        let kind = if table { "Table" } else { "Figure" };
        let previous = &mut self.captions.previous[usize::from(table)];
        let command = if previous.checked_add(1) == Some(value) {
            format!(r" SEQ {kind} \* ARABIC ")
        } else {
            // Account for explicit counter resets and uncaptioned figures.
            format!(r" SEQ {kind} \r {value} \* ARABIC ")
        };
        *previous = value;
        let id = self.bookmark_start(dest);
        self.field(&command, &text, style, false);
        self.bookmark_end(id);
    }
}
