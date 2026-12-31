//! Paragraph formatting shared by conversion and Word serialization.

use typst_library::diag::{StrResult, bail};
use typst_library::docx::DocxParElem;
use typst_library::foundations::StyleChain;
use typst_library::layout::{Abs, AlignElem, FixedAlignment};
use typst_library::model::ParElem;
use typst_library::text::TextElem;
use xmlwriter::XmlWriter;

/// Lengths in twentieths of a point. Leave unspecified properties unset so
/// that named Word styles can still provide their own defaults.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct ParagraphLayout {
    before: Option<i32>,
    after: Option<i32>,
    line: Option<(i32, &'static str)>,
    indent: Option<(i32, i32)>,
    pub alignment: Option<&'static str>,
    pub keep_next: Option<bool>,
    pub keep_lines: Option<bool>,
    pub page_break_before: Option<bool>,
    pub widow_control: Option<bool>,
}

impl ParagraphLayout {
    pub fn new(elem: &ParElem, styles: StyleChain, consecutive: bool) -> StrResult<Self> {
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
        let line = if let Some(height) = styles.resolve(DocxParElem::line) {
            Some((checked_twips(height, "line", 1)?, "exact"))
        } else if elem.leading.is_set() || styles.has(ParElem::leading) {
            Some((twips(size + elem.leading.resolve(styles)).max(1), "atLeast"))
        } else {
            None
        };
        let before = styles
            .resolve(DocxParElem::before)
            .map(|length| checked_twips(length, "before", 0))
            .transpose()?
            .or(gap);
        let after = styles
            .resolve(DocxParElem::after)
            .map(|length| checked_twips(length, "after", 0))
            .transpose()?
            .or(gap);
        Ok(Self {
            before,
            after,
            line,
            indent,
            alignment,
            keep_next: styles.get(DocxParElem::keep_next),
            keep_lines: styles.get(DocxParElem::keep_lines),
            page_break_before: styles.get(DocxParElem::page_break_before),
            widow_control: styles.get(DocxParElem::widow_control),
        })
    }

    pub fn write(&self, w: &mut XmlWriter, in_list: bool) {
        if self.before.is_some() || self.after.is_some() || self.line.is_some() {
            w.start_element("w:spacing");
            if let Some(before) = self.before {
                w.write_attribute("w:before", &before);
            }
            if let Some(after) = self.after {
                w.write_attribute("w:after", &after);
            }
            if let Some((line, rule)) = self.line {
                w.write_attribute("w:line", &line);
                w.write_attribute("w:lineRule", rule);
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

fn checked_twips(length: Abs, name: &str, min: i32) -> StrResult<i32> {
    let min = f64::from(min) / 20.;
    if !(min..=1584.).contains(&length.to_pt()) {
        bail!("docx.par {name} must be between {min}pt and 1584pt");
    }
    Ok(twips(length))
}

fn twips(length: Abs) -> i32 {
    (length.to_pt() * 20.).round().clamp(-31680., 31680.) as i32
}
