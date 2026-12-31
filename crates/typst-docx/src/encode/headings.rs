//! Editable decimal and Chinese heading numbers and references to their paragraphs.

use std::collections::HashSet;

use typst_library::introspection::Location;
use typst_library::model::NumberingPattern;
use xmlwriter::XmlWriter;

use super::{Body, Node, RunStyle, anchor, field_char, run, val};

/// Heading numbering uses one shared list, independent of ordinary lists.
pub(super) const NUM_ID: usize = 1;

/// Only replace patterns that Word can reproduce exactly. Typst repeats
/// the final component for deeper headings and supports arbitrary separators.
pub(crate) fn supported(pattern: &NumberingPattern) -> bool {
    let Some((first, system)) = pattern.pieces.first() else { return false };
    if !first.is_empty() || !matches!(system.shorthand(), Some("1" | "一")) {
        return false;
    }
    if pattern.suffix == "、" {
        return chinese(pattern) && pattern.pieces.len() == 1;
    }
    matches!(pattern.suffix.as_str(), "" | ".")
        && pattern
            .pieces
            .iter()
            .skip(1)
            .all(|(prefix, other)| other == system && matches!(prefix.as_str(), "" | "."))
}

/// Word's Chinese counting style uses 〇 for internal zeros, whereas Typst
/// writes 零. Keep larger numbers as text when this distinction matters.
fn chinese(pattern: &NumberingPattern) -> bool {
    pattern
        .pieces
        .first()
        .is_some_and(|(_, system)| system.shorthand() == Some("一"))
}

#[derive(Default)]
pub(super) struct Headings {
    pattern: Option<NumberingPattern>,
    targets: HashSet<Location>,
}

impl Headings {
    /// Simulate Word's counter before serializing any forward references.
    /// A skipped level, explicit reset or change of pattern can diverge from
    /// Typst's actual counter. Preserve those numbers and references as text.
    pub fn collect(nodes: &[Node]) -> Self {
        let mut result = Self::default();
        let mut counters = Vec::<u64>::new();
        for node in nodes {
            let Node::Paragraph { heading: Some(level), body, .. } = node else {
                continue;
            };
            let Some(Node::HeadingNumber { dest, pattern, text }) = body.first() else {
                continue;
            };
            if *level > counters.len() + 1
                || result.pattern.as_ref().is_some_and(|p| p != pattern)
            {
                continue;
            }
            let mut next = counters.clone();
            next.resize(*level, 0);
            next[level - 1] += 1;
            if chinese(pattern) && text.contains('零') {
                continue;
            }
            if pattern.apply(None, &next).is_ok_and(|s| s.as_str() == text) {
                result.pattern.get_or_insert_with(|| pattern.clone());
                result.targets.insert(*dest);
                counters = next;
            }
        }
        result
    }

    pub fn contains(&self, loc: Location) -> bool {
        self.targets.contains(&loc)
    }

    pub fn write(&self, w: &mut XmlWriter) {
        let Some(pattern) = &self.pattern else { return };
        let format = if chinese(pattern) { "chineseCountingThousand" } else { "decimal" };
        w.start_element("w:abstractNum");
        w.write_attribute("w:abstractNumId", "2");
        val(w, "w:multiLevelType", "multilevel");
        for level in 1..=9 {
            w.start_element("w:lvl");
            w.write_attribute("w:ilvl", &(level - 1));
            val(w, "w:start", 1);
            val(w, "w:numFmt", format);
            val(w, "w:suff", "space");
            // Each component renders as one character for the first nine
            // digits. Keep the separators and trailing punctuation verbatim.
            let digits = &[1, 2, 3, 4, 5, 6, 7, 8, 9][..level];
            let rendered = pattern.apply(None, digits).unwrap();
            let mut label = String::new();
            let mut digit = b'1';
            for c in rendered.chars() {
                if matches!(c, '.' | '、') {
                    label.push(c);
                } else {
                    label.push('%');
                    label.push(char::from(digit));
                    digit += 1;
                }
            }
            val(w, "w:lvlText", label);
            val(w, "w:lvlJc", "left");
            w.end_element();
        }
        w.end_element();
        w.start_element("w:num");
        w.write_attribute("w:numId", &NUM_ID);
        val(w, "w:abstractNumId", 2);
        w.end_element();
    }
}

impl Body {
    pub(super) fn bookmark_start(&mut self, loc: Location) -> usize {
        let id = self.bookmark(loc);
        self.doc.start_element("w:bookmarkStart");
        self.doc.write_attribute("w:id", &id);
        self.doc.write_attribute("w:name", &anchor(id));
        self.doc.end_element();
        id
    }

    pub(super) fn bookmark_end(&mut self, id: usize) {
        self.doc.start_element("w:bookmarkEnd");
        self.doc.write_attribute("w:id", &id);
        self.doc.end_element();
    }

    pub(super) fn reference(
        &mut self,
        dest: Location,
        page: bool,
        text: &str,
        style: &RunStyle,
    ) {
        let name = anchor(self.bookmark(dest));
        let command = if page {
            format!(r" PAGEREF {name} \h ")
        } else if self.headings.pattern.as_ref().is_some_and(|p| p.suffix == "、") {
            // Strip trailing Chinese punctuation from a single-level reference.
            format!(r" REF {name} \w \t \h ")
        } else {
            // Full context keeps ancestor numbers even for nearby headings.
            format!(r" REF {name} \w \h ")
        };
        field_char(&mut self.doc, "begin");
        self.doc.start_element("w:r");
        self.doc.start_element("w:instrText");
        self.doc.write_attribute("xml:space", "preserve");
        self.doc.write_text(&command);
        self.doc.end_element();
        self.doc.end_element();
        field_char(&mut self.doc, "separate");
        run(&mut self.doc, text, style, true);
        field_char(&mut self.doc, "end");
    }
}
