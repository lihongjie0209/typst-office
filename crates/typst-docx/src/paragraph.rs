//! Paragraph formatting shared by conversion and Word serialization.

use typst_library::foundations::StyleChain;
use typst_library::layout::{Abs, AlignElem, FixedAlignment};
use typst_library::model::ParElem;
use typst_library::text::TextElem;
use xmlwriter::XmlWriter;

/// Lengths in twentieths of a point. Leave unspecified properties unset so
/// that named Word styles can still provide their own defaults.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct ParagraphLayout {
    gap: Option<i32>,
    line: Option<i32>,
    indent: Option<(i32, i32)>,
    pub alignment: Option<&'static str>,
}

impl ParagraphLayout {
    pub fn new(elem: &ParElem, styles: StyleChain, consecutive: bool) -> Self {
        let size = styles.resolve(TextElem::size);
        let align = styles.resolve(AlignElem::alignment).x;
        let start: FixedAlignment = styles.resolve(TextElem::dir).start().into();
        let first = elem.first_line_indent.get(styles);
        let indent = if elem.first_line_indent.is_set()
            || styles.has(ParElem::first_line_indent)
            || elem.hanging_indent.is_set()
            || styles.has(ParElem::hanging_indent)
        {
            let initial = if (first.all() || consecutive) && align == start {
                twips(first.amount().at(size))
            } else {
                0
            };
            let rest = twips(elem.hanging_indent.resolve(styles));
            Some((initial, rest))
        } else {
            None
        };

        let alignment = if elem.justify.get(styles) && align == start {
            Some("both")
        } else if styles.has(AlignElem::alignment)
            || elem.justify.is_set()
            || styles.has(ParElem::justify)
        {
            Some(match align {
                FixedAlignment::Start => "left",
                FixedAlignment::Center => "center",
                FixedAlignment::End => "right",
            })
        } else {
            None
        };

        let gap = (elem.spacing.is_set() || styles.has(ParElem::spacing))
            .then(|| twips(elem.spacing.resolve(styles)).max(0));
        // Approximate text height by one em. Let Word expand tall lines for
        // mixed fonts, equations and inline pictures rather than clip them.
        let line = (elem.leading.is_set() || styles.has(ParElem::leading))
            .then(|| twips(size + elem.leading.resolve(styles)).max(1));
        Self { gap, line, indent, alignment }
    }

    pub fn write(&self, w: &mut XmlWriter, in_list: bool) {
        if self.gap.is_some() || self.line.is_some() {
            w.start_element("w:spacing");
            if let Some(gap) = self.gap {
                w.write_attribute("w:before", &gap);
                w.write_attribute("w:after", &gap);
            }
            if let Some(line) = self.line {
                w.write_attribute("w:line", &line);
                w.write_attribute("w:lineRule", "atLeast");
            }
            w.end_element();
        }
        // Lists already have a hanging indent for the marker.
        if !in_list && let Some((initial, rest)) = self.indent {
            w.start_element("w:ind");
            w.write_attribute("w:left", &rest);
            // Typst measures both offsets from the margin, whereas Word
            // measures the first line relative to subsequent lines.
            if initial < rest {
                w.write_attribute("w:hanging", &(rest - initial));
            } else {
                w.write_attribute("w:firstLine", &(initial - rest));
            }
            w.end_element();
        }
    }
}

fn twips(length: Abs) -> i32 {
    (length.to_pt() * 20.).round().clamp(-31680., 31680.) as i32
}
