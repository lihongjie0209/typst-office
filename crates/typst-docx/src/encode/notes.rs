//! Native Word footnotes and cross-references to the same note.

use std::collections::HashMap;
use std::mem;

use typst_library::diag::{SourceResult, bail};
use typst_library::foundations::Label;
use xmlwriter::XmlWriter;

use super::{Body, Node, PACKAGE, REL, WORD, empty, val, xml};

#[derive(Default)]
pub(super) struct Notes {
    labels: HashMap<Label, usize>,
    next: usize,
    pub writing: bool,
    pub pending: bool,
}

pub(super) struct Parts {
    pub xml: String,
    pub rels: Option<String>,
}

impl Notes {
    /// Assign IDs in reading order before writing any forward references.
    pub fn collect(nodes: &[Node]) -> SourceResult<(Self, Vec<&[Node]>)> {
        let mut notes = Notes::default();
        let mut entries = vec![];
        let mut refs = vec![];
        let mut stack = vec![nodes.iter()];
        while let Some(iter) = stack.last_mut() {
            match iter.next() {
                None => {
                    stack.pop();
                }
                Some(Node::Footnote { label, body }) => {
                    entries.push(body.as_slice());
                    if let Some(label) = label {
                        // Zero flags ambiguous labels, which are fine if unused.
                        notes
                            .labels
                            .entry(*label)
                            .and_modify(|id| *id = 0)
                            .or_insert(entries.len());
                    }
                    stack.push(body.iter());
                }
                Some(Node::NoteRef { target, span }) => refs.push((*target, *span)),
                Some(
                    Node::Paragraph { body, .. }
                    | Node::Link { body, .. }
                    | Node::InternalLink { body, .. },
                ) => stack.push(body.iter()),
                Some(Node::Table { rows, .. }) => {
                    stack
                        .extend(rows.iter().flatten().rev().map(|cell| cell.body.iter()));
                }
                Some(Node::List { items, .. }) => {
                    stack.extend(items.iter().rev().map(|item| item.iter()));
                }
                Some(_) => {}
            }
        }
        for (target, span) in refs {
            match notes.labels.get(&target) {
                None => bail!(span, "no DOCX footnote with label {target:?}"),
                Some(0) => bail!(span, "multiple DOCX footnotes with label {target:?}"),
                _ => {}
            }
        }
        Ok((notes, entries))
    }
}

impl Body {
    pub(super) fn note_marker(&mut self, labelled: bool) {
        self.notes.next += 1;
        let id = self.notes.next;
        // Keep note-only bookmarks separate from general document anchors.
        let bookmark = 1_000_000_000 + id;
        if labelled {
            self.doc.start_element("w:bookmarkStart");
            self.doc.write_attribute("w:id", &bookmark);
            self.doc.write_attribute_fmt("w:name", format_args!("Note{id}"));
            self.doc.end_element();
        }
        marker(&mut self.doc, Some(id));
        if labelled {
            self.doc.start_element("w:bookmarkEnd");
            self.doc.write_attribute("w:id", &bookmark);
            self.doc.end_element();
        }
    }

    /// Refer to an existing note without introducing a second footnote entry.
    pub(super) fn note_reference(&mut self, target: Label) {
        let id = self.notes.labels[&target];
        self.doc.start_element("w:fldSimple");
        self.doc
            .write_attribute_fmt("w:instr", format_args!(r" NOTEREF Note{id} \h "));
        start_marker(&mut self.doc);
        self.doc.start_element("w:t");
        self.doc.write_text(&id.to_string());
        self.doc.end_element();
        self.doc.end_element();
        self.doc.end_element();
    }

    /// Reuse the paragraph and run encoders, keeping numbering and media
    /// document-wide while links and image relationships are part-local.
    pub(super) fn footnotes(&mut self, entries: &[&[Node]]) -> Option<Parts> {
        if entries.is_empty() {
            return None;
        }
        let mut notes = xml("w:footnotes", WORD);
        notes.write_attribute("xmlns:r", REL);
        notes.write_attribute(
            "xmlns:m",
            "http://schemas.openxmlformats.org/officeDocument/2006/math",
        );
        for (id, kind) in [(-1, "separator"), (0, "continuationSeparator")] {
            notes.start_element("w:footnote");
            notes.write_attribute("w:type", kind);
            notes.write_attribute("w:id", &id);
            notes.start_element("w:p");
            notes.start_element("w:r");
            empty(&mut notes, &format!("w:{kind}"));
            notes.end_element();
            notes.end_element();
            notes.end_element();
        }
        let main = mem::replace(&mut self.doc, notes);
        let rels = mem::replace(&mut self.rels, xml("Relationships", PACKAGE));
        let initial = (self.links, self.images.len());
        self.notes.writing = true;
        for (index, entry) in entries.iter().enumerate() {
            self.doc.start_element("w:footnote");
            self.doc.write_attribute("w:id", &(index + 1));
            self.notes.pending = true;
            self.blocks(entry, None);
            self.doc.end_element();
        }
        self.notes.writing = false;
        let xml = mem::replace(&mut self.doc, main).end_document();
        let part_rels = mem::replace(&mut self.rels, rels);
        let rels = (initial != (self.links, self.images.len()))
            .then(|| part_rels.end_document());
        Some(Parts { xml, rels })
    }
}

fn start_marker(w: &mut XmlWriter) {
    w.start_element("w:r");
    w.start_element("w:rPr");
    val(w, "w:rStyle", "FootnoteReference");
    w.end_element();
}

pub(super) fn marker(w: &mut XmlWriter, id: Option<usize>) {
    start_marker(w);
    if let Some(id) = id {
        w.start_element("w:footnoteReference");
        w.write_attribute("w:id", &id);
        w.end_element();
    } else {
        empty(w, "w:footnoteRef");
    }
    w.end_element();
}

pub(super) fn styles(w: &mut XmlWriter) {
    w.start_element("w:style");
    w.write_attribute("w:type", "character");
    w.write_attribute("w:styleId", "FootnoteReference");
    val(w, "w:name", "footnote reference");
    w.start_element("w:rPr");
    val(w, "w:vertAlign", "superscript");
    w.end_element();
    w.end_element();

    w.start_element("w:style");
    w.write_attribute("w:type", "paragraph");
    w.write_attribute("w:styleId", "FootnoteText");
    val(w, "w:name", "footnote text");
    val(w, "w:basedOn", "Normal");
    w.start_element("w:rPr");
    val(w, "w:sz", 20);
    w.end_element();
    w.end_element();
}
