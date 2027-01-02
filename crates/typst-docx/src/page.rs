//! Page geometry, resolved independently of Word's pagination.
use typst_library::diag::{SourceResult, bail};
use typst_library::docx::{PageNumberFormat, SectionStart};
use typst_library::foundations::{Resolve, Smart, StyleChain};
use typst_library::layout::{
    Abs, ColumnsElem, Length, PageElem, Paper, Rel, Sides, Size,
};
use typst_syntax::Span;
use xmlwriter::XmlWriter;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Page {
    size: Size,
    margin: Sides<Abs>,
    columns: usize,
    gutter: Abs,
    separator: bool,
    pub start: Option<SectionStart>,
    pub page_start: Option<usize>,
    pub page_format: Option<PageNumberFormat>,
    pub running: [Option<usize>; 6],
    pub title_page: bool,
    pub even_pages: bool,
}

impl Page {
    pub fn new(styles: StyleChain) -> Self {
        let mut size = Size::new(
            styles.resolve(PageElem::width).unwrap_or(Paper::A4.width()),
            styles.resolve(PageElem::height).unwrap_or(Paper::A4.height()),
        );
        if styles.get(PageElem::flipped) {
            std::mem::swap(&mut size.x, &mut size.y);
        }
        // Use the same default margins as typst-layout's page runs.
        let default = Rel::<Length>::from((2.5 / 21.0) * size.x.min(size.y));
        let margin = styles
            .get(PageElem::margin)
            .unwrap_or_default()
            .sides
            .map(|side| side.and_then(Smart::custom).unwrap_or(default))
            .resolve(styles)
            .relative_to(size);
        let columns = styles.get(PageElem::columns).get();
        // As in paged flow, percentages refer to the entire text area.
        // Ignore column styles in one-column sections to avoid unintended
        // section breaks when a nested container changes its gutter.
        let gutter = if columns > 1 {
            styles
                .resolve(ColumnsElem::gutter)
                .relative_to(size.x - margin.left - margin.right)
        } else {
            Abs::zero()
        };
        Self {
            size,
            margin,
            columns,
            gutter,
            separator: columns > 1 && styles.get_ref(ColumnsElem::separator).is_some(),
            start: None,
            page_start: None,
            page_format: None,
            running: [None; 6],
            title_page: false,
            even_pages: false,
        }
    }

    /// Word limits each page dimension and margin to 31,680 twips.
    pub fn validate(self, span: Span) -> SourceResult<()> {
        for (name, value) in [
            ("width", self.size.x),
            ("height", self.size.y),
            ("left margin", self.margin.left),
            ("right margin", self.margin.right),
            ("top margin", self.margin.top),
            ("bottom margin", self.margin.bottom),
        ] {
            if !(0.0..=31_680.0).contains(&(value.to_pt() * 20.0).round()) {
                bail!(span, "DOCX page {name} must be between 0 and 22 inches");
            }
        }
        if self.columns > 45 {
            bail!(span, "DOCX supports at most 45 columns per page");
        }
        if self.columns > 1 {
            // Validate the actual rounded Word dimensions too. Rounding a
            // small column can otherwise produce an invalid zero-width track.
            let twips = |len: Abs| (len.to_pt() * 20.).round();
            let width =
                twips(self.size.x) - twips(self.margin.left) - twips(self.margin.right);
            let columns = self.columns as f64;
            if !self.gutter.to_pt().is_finite() || self.gutter < Abs::zero() {
                bail!(span, "DOCX column gutter must be finite and non-negative");
            }
            if width - (columns - 1.) * twips(self.gutter) < columns
                || self.area().x <= Abs::zero()
            {
                bail!(
                    span,
                    "DOCX column gutter and margins leave insufficient space for the columns"
                );
            }
        }
        Ok(())
    }

    /// The flow region for a paragraph, table, image or fallback graphic.
    pub fn area(self) -> Size {
        let mut area = self.size - self.margin.sum_by_axis();
        if self.columns > 1 {
            let count = self.columns as f64;
            area.x = (area.x - self.gutter * (count - 1.)) / count;
        }
        area
    }

    pub fn write(self, w: &mut XmlWriter) {
        let twips = |len: Abs| (len.to_pt() * 20.).round() as u32;
        w.start_element("w:sectPr");
        crate::encode::running::references(w, self.running);
        if let Some(start) = self.start {
            w.start_element("w:type");
            w.write_attribute(
                "w:val",
                match start {
                    SectionStart::NextPage => "nextPage",
                    SectionStart::OddPage => "oddPage",
                    SectionStart::EvenPage => "evenPage",
                    SectionStart::Continuous => "continuous",
                },
            );
            w.end_element();
        }
        w.start_element("w:pgSz");
        w.write_attribute("w:w", &twips(self.size.x));
        w.write_attribute("w:h", &twips(self.size.y));
        if self.size.x > self.size.y {
            w.write_attribute("w:orient", "landscape");
        }
        w.end_element();
        w.start_element("w:pgMar");
        w.write_attribute("w:top", &twips(self.margin.top));
        w.write_attribute("w:bottom", &twips(self.margin.bottom));
        w.write_attribute("w:left", &twips(self.margin.left));
        w.write_attribute("w:right", &twips(self.margin.right));
        w.write_attribute("w:header", &(twips(self.margin.top) / 2));
        w.write_attribute("w:footer", &(twips(self.margin.bottom) / 2));
        w.write_attribute("w:gutter", "0");
        w.end_element();
        if self.page_format.is_some() || self.page_start.is_some() {
            w.start_element("w:pgNumType");
            if let Some(format) = self.page_format {
                w.write_attribute(
                    "w:fmt",
                    match format {
                        PageNumberFormat::Decimal => "decimal",
                        PageNumberFormat::LowerRoman => "lowerRoman",
                        PageNumberFormat::UpperRoman => "upperRoman",
                        PageNumberFormat::LowerLetter => "lowerLetter",
                        PageNumberFormat::UpperLetter => "upperLetter",
                    },
                );
            }
            if let Some(start) = self.page_start {
                w.write_attribute("w:start", &start);
            }
            w.end_element();
        }
        if self.columns > 1 {
            w.start_element("w:cols");
            w.write_attribute("w:num", &self.columns);
            w.write_attribute("w:equalWidth", "1");
            w.write_attribute("w:space", &twips(self.gutter));
            if self.separator {
                w.write_attribute("w:sep", "1");
            }
            w.end_element();
        }
        if self.title_page {
            w.start_element("w:titlePg");
            w.end_element();
        }
        w.end_element();
    }
}
