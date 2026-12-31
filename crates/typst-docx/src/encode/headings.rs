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
    let Some((first, _)) = pattern.pieces.first() else { return false };
    let affixes = (first.as_str(), pattern.suffix.as_str());
    let supported = match affixes {
        ("", "" | "." | ")" | "）")
        | ("(", ")")
        | ("（", "）")
        | ("第", "章" | "节" | "篇" | "条" | "部分") => true,
        ("", "、") => pattern.pieces.len() == 1,
        _ => false,
    };
    supported
        && pattern.pieces.iter().enumerate().all(|(i, (prefix, system))| {
            (i == 0 || matches!(prefix.as_str(), "" | "."))
                && matches!(system.shorthand(), Some("1" | "一"))
        })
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
            // Word uses 〇 where Typst writes 零 for internal zeros.
            if text.contains('零') {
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

    /// Word retains ASCII parentheses even with REF \t. The same switch
    /// can remove internal punctuation from a decorated multilevel number.
    /// Keep those references as hyperlinks with the original Typst text.
    pub fn can_reference(&self, loc: Location, text: &str) -> bool {
        self.contains(loc)
            && self.pattern.as_ref().is_some_and(|pattern| {
                pattern.suffix != ")" && !(strip_affixes(pattern) && text.contains('.'))
            })
    }

    pub fn write(&self, w: &mut XmlWriter) {
        let Some(pattern) = &self.pattern else { return };
        w.start_element("w:abstractNum");
        w.write_attribute("w:abstractNumId", "2");
        val(w, "w:multiLevelType", "multilevel");
        let pieces =
            pattern.pieces.iter().chain(pattern.pieces.last().into_iter().cycle());
        for (level, (_, system)) in (1..=9).zip(pieces) {
            let format = if system.shorthand() == Some("一") {
                "chineseCountingThousand"
            } else {
                "decimal"
            };
            w.start_element("w:lvl");
            w.write_attribute("w:ilvl", &(level - 1));
            val(w, "w:start", 1);
            val(w, "w:numFmt", format);
            val(w, "w:suff", "space");
            // Rendering all ones gives one unambiguous marker per counter.
            // Let Typst repeat the last prefix or suffix at deeper levels.
            let rendered = pattern.apply(None, &[1; 9][..level]).unwrap();
            let mut label = String::new();
            let mut digit = b'1';
            for c in rendered.chars() {
                if matches!(c, '1' | '一') {
                    label.push('%');
                    label.push(char::from(digit));
                    digit += 1;
                } else {
                    label.push(c);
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

fn strip_affixes(pattern: &NumberingPattern) -> bool {
    !matches!(pattern.suffix.as_str(), "" | ".")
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
        } else if self.captions.contains(dest) {
            format!(r" REF {name} \h ")
        } else if self.headings.pattern.as_ref().is_some_and(strip_affixes) {
            // Typst trims the outer prefix and suffix of a reference.
            format!(r" REF {name} \w \t \h ")
        } else {
            // Full context keeps ancestor numbers even for nearby headings.
            format!(r" REF {name} \w \h ")
        };
        self.field(&command, text, style, true);
    }

    pub(super) fn field(
        &mut self,
        command: &str,
        text: &str,
        style: &RunStyle,
        link: bool,
    ) {
        field_char(&mut self.doc, "begin");
        self.doc.start_element("w:r");
        self.doc.start_element("w:instrText");
        self.doc.write_attribute("xml:space", "preserve");
        self.doc.write_text(command);
        self.doc.end_element();
        self.doc.end_element();
        field_char(&mut self.doc, "separate");
        run(&mut self.doc, text, style, link);
        field_char(&mut self.doc, "end");
    }
}
