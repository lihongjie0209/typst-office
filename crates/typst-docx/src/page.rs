//! Page geometry, resolved independently of Word's pagination.
use typst_library::diag::{SourceResult, bail};
use typst_library::foundations::{Resolve, Smart, StyleChain};
use typst_library::layout::{Abs, Length, PageElem, Paper, Rel, Sides, Size};
use typst_syntax::Span;
use xmlwriter::XmlWriter;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Page {
    size: Size,
    margin: Sides<Abs>,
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
        Self {
            size,
            margin,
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
        Ok(())
    }

    pub fn area(self) -> Size {
        self.size - self.margin.sum_by_axis()
    }

    pub fn write(self, w: &mut XmlWriter) {
        let twips = |len: Abs| (len.to_pt() * 20.).round() as u32;
        w.start_element("w:sectPr");
        crate::encode::running::references(w, self.running);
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
        if self.title_page {
            w.start_element("w:titlePg");
            w.end_element();
        }
        w.end_element();
    }
}
