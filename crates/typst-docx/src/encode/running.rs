//! Per-section running text. Word paginates the document, so the two counter
//! slots of a page numbering pattern must remain live Word fields.
use typst_library::diag::{SourceResult, bail, warning};
use typst_library::docx::{PageNumberFormat, SectionElem, SectionStart};
use typst_library::engine::Engine;
use typst_library::foundations::{
    Content, Packed, Resolve, SequenceElem, Smart, StyleChain, StyledElem,
};
use typst_library::layout::{AlignElem, FixedAlignment, OuterVAlignment, PageElem};
use typst_library::model::{EmphElem, Numbering, ParbreakElem, StrongElem};
use typst_library::routines::Pair;
use typst_library::text::{LinebreakElem, SpaceElem, TextElem};
use typst_library::visualize::Paint;
use typst_syntax::Span;
use xmlwriter::XmlWriter;

use super::{WORD, run, val, xml};
use crate::{Node, RunStyle, page::Page};

// Each pair has a header followed by a footer. Relationship IDs are
// allocated per kind, independently of the variant.
const KINDS: [&str; 2] = ["header", "footer"];
const VARIANTS: [&str; 3] = ["default", "first", "even"];

#[derive(Clone, Debug)]
pub(crate) struct Section {
    pub page: Page,
    parts: [Option<String>; 6],
}

/// The effective settings, independent of the Word relationship IDs.
#[derive(Clone, Debug, PartialEq)]
enum Source {
    Blank,
    Text(Content),
    Number(Numbering, FixedAlignment, bool),
}

#[derive(Default)]
pub(crate) struct Sections {
    previous: Option<(Page, [Option<Source>; 6])>,
    ids: [usize; 2],
    overrides: [Smart<Option<Content>>; 4],
    explicit: bool,
    start: Option<SectionStart>,
    page_start: Option<usize>,
    page_format: Option<PageNumberFormat>,
    even_pages: bool,
}

impl Sections {
    pub fn new(children: &[Pair<'_>]) -> Self {
        // Word's even-page setting applies to the entire document. Earlier
        // sections must also include their regular content on even pages.
        let even_pages = children.iter().any(|&(child, styles)| {
            child.to_packed::<SectionElem>().is_some_and(|section| {
                section.even_header.get_ref(styles).is_custom()
                    || section.even_footer.get_ref(styles).is_custom()
            })
        });
        Self { even_pages, ..Self::default() }
    }

    pub fn configure(
        &mut self,
        section: &Packed<SectionElem>,
        styles: StyleChain,
    ) -> SourceResult<()> {
        self.start = section.start.get(styles);
        self.page_start = section.page_start.get(styles);
        if self.page_start.is_some_and(|n| n > 0x7FFF) {
            bail!(section.span(), "DOCX page-start must be between 0 and 32767");
        }
        self.page_format = section.page_format.get(styles);
        self.overrides = [
            section.first_header.get_cloned(styles),
            section.first_footer.get_cloned(styles),
            section.even_header.get_cloned(styles),
            section.even_footer.get_cloned(styles),
        ];
        self.explicit = true;
        Ok(())
    }

    pub fn start(
        &mut self,
        engine: &mut Engine,
        styles: StyleChain,
        span: Span,
    ) -> SourceResult<Option<Node>> {
        let mut page = Page::new(styles);
        page.page_format = self.page_format;
        let align = styles.get(PageElem::number_align);
        let at_top = matches!(align.y(), Some(OuterVAlignment::Top));
        let source = |text: &Smart<Option<Content>>, top: bool| match text {
            Smart::Custom(value) => value.clone().map(Source::Text),
            Smart::Auto if top == at_top => {
                let numbering = styles.get_cloned(PageElem::numbering)?;
                let horizontal = align.x().unwrap_or_default().resolve(styles);
                Some(Source::Number(numbering, horizontal, self.page_format.is_some()))
            }
            Smart::Auto => None,
        };
        let regular = [
            source(styles.get_ref(PageElem::header), true),
            source(styles.get_ref(PageElem::footer), false),
        ];
        page.title_page = self.overrides[..2].iter().any(Smart::is_custom);
        page.even_pages = self.even_pages;
        let sources = std::array::from_fn(|i| {
            if i < 2 {
                return regular[i].clone();
            }
            if (i < 4 && !page.title_page) || (i >= 4 && !page.even_pages) {
                return None;
            }
            Some(match &self.overrides[i - 2] {
                Smart::Custom(Some(body)) => Source::Text(body.clone()),
                Smart::Custom(None) => Source::Blank,
                Smart::Auto => regular[i % 2].clone().unwrap_or(Source::Blank),
            })
        });
        let mut previous = self.previous.as_ref().map(|(p, _)| *p);
        if let Some(p) = &mut previous {
            p.running = [None; 6];
        }
        if !self.explicit
            && previous == Some(page)
            && self.previous.as_ref().is_some_and(|(_, s)| *s == sources)
        {
            return Ok(None);
        }
        self.explicit = false;
        page.validate(span)?;

        // Omitting a reference inherits the previous section's running text.
        // Emit an explicit empty part when clearing a previous header/footer.
        let parts = std::array::from_fn(|i| {
            if (2..4).contains(&i) && !page.title_page {
                return None;
            }
            let after = sources[i].as_ref();
            if let Some((last, old)) = &self.previous {
                if old[i].as_ref() == after {
                    page.running[i] = last.running[i];
                    return None;
                }
            } else if after.is_none() {
                return None;
            }
            let kind = i % 2;
            self.ids[kind] += 1;
            page.running[i] = Some(self.ids[kind]);
            Some(render(engine, span, kind, after))
        });
        // Restart and break type apply only once. Geometry changes within
        // this section retain the number format and continue counting.
        self.previous = Some((page, sources));
        page.start = self.start.take();
        page.page_start = self.page_start.take();
        let output = Section { page, parts };
        Ok(Some(Node::Page(Box::new(output))))
    }
}

pub(crate) fn parts(
    nodes: &[Node],
) -> impl Iterator<Item = (&'static str, String, &str)> {
    nodes
        .iter()
        .filter_map(|node| match node {
            Node::Page(section) => Some(section),
            _ => None,
        })
        .flat_map(|section| {
            section.parts.iter().enumerate().filter_map(move |(i, part)| {
                let kind = KINDS[i % 2];
                let id = section.page.running[i]?;
                Some((kind, format!("{kind}{id}"), part.as_deref()?))
            })
        })
}

pub(crate) fn references(w: &mut XmlWriter, ids: [Option<usize>; 6]) {
    for (i, id) in ids.into_iter().enumerate() {
        if let Some(id) = id {
            w.start_element(if i % 2 == 0 {
                "w:headerReference"
            } else {
                "w:footerReference"
            });
            w.write_attribute("w:type", VARIANTS[i / 2]);
            w.write_attribute_fmt("r:id", format_args!("{}{id}", KINDS[i % 2]));
            w.end_element();
        }
    }
}

fn render(engine: &mut Engine, span: Span, i: usize, source: Option<&Source>) -> String {
    let mut w = xml(if i == 0 { "w:hdr" } else { "w:ftr" }, WORD);
    w.start_element("w:p");
    let normal = RunStyle::default();
    match source {
        Some(Source::Text(body)) => {
            let mut body = body;
            if let Some(aligned) = body.to_packed::<AlignElem>() {
                let styles = StyleChain::default();
                let x = aligned.alignment.get(styles).x().unwrap_or_default();
                alignment(&mut w, x.resolve(styles));
                body = &aligned.body;
            }
            text(&mut w, engine, body, &normal, 0);
        }
        Some(Source::Number(Numbering::Pattern(pattern), align, native_format)) => {
            alignment(&mut w, *align);
            for (index, (prefix, system)) in pattern.pieces.iter().take(2).enumerate() {
                run(&mut w, prefix, &normal, false);
                let format = match system.shorthand() {
                    // Let the PAGE field inherit the section format. The
                    // total number of pages still follows the second pattern.
                    _ if index == 0 && *native_format => "",
                    Some("1") => "",
                    Some("i") => " \\* roman",
                    Some("I") => " \\* ROMAN",
                    Some("a") => " \\* alphabetic",
                    Some("A") => " \\* ALPHABETIC",
                    _ => {
                        engine.sink.warn(warning!(span, "unsupported page numeral system in DOCX, using decimal numbers"));
                        ""
                    }
                };
                field(&mut w, if index == 0 { "PAGE" } else { "NUMPAGES" }, format);
            }
            run(&mut w, &pattern.suffix, &normal, false);
        }
        Some(Source::Number(Numbering::Func(_), _, _)) => {
            engine.sink.warn(warning!(span, "custom page numbering functions are unsupported in DOCX"; hint: "use a page numbering pattern such as \"1 / 1\""));
        }
        Some(Source::Blank) | None => {}
    }
    w.end_document()
}

fn alignment(w: &mut XmlWriter, align: FixedAlignment) {
    w.start_element("w:pPr");
    val(
        w,
        "w:jc",
        match align {
            FixedAlignment::Start => "left",
            FixedAlignment::Center => "center",
            FixedAlignment::End => "right",
        },
    );
    w.end_element();
}

/// Support literal running text without evaluating page-dependent expressions
/// using fabricated page numbers.
fn text(
    w: &mut XmlWriter,
    engine: &mut Engine,
    c: &Content,
    style: &RunStyle,
    depth: usize,
) {
    if depth >= 128 {
        engine
            .sink
            .warn(warning!(c.span(), "DOCX running text nesting limit exceeded"));
    } else if let Some(seq) = c.to_packed::<SequenceElem>() {
        for child in &seq.children {
            text(w, engine, child, style, depth + 1);
        }
    } else if let Some(elem) = c.to_packed::<TextElem>() {
        run(w, &elem.text, style, false);
    } else if c.is::<SpaceElem>() {
        run(w, " ", style, false);
    } else if c.is::<LinebreakElem>() || c.is::<ParbreakElem>() {
        run(w, "\n", style, false);
    } else if let Some(elem) = c.to_packed::<StrongElem>() {
        text(w, engine, &elem.body, &RunStyle { bold: true, ..style.clone() }, depth + 1);
    } else if let Some(elem) = c.to_packed::<EmphElem>() {
        text(
            w,
            engine,
            &elem.body,
            &RunStyle { italic: true, ..style.clone() },
            depth + 1,
        );
    } else if let Some(elem) = c.to_packed::<StyledElem>() {
        let styles = StyleChain::new(&elem.styles);
        let mut style = style.clone();
        crate::convert::apply_fonts(&mut style, styles, engine);
        if styles.has(TextElem::size) {
            style.size_pt = Some(styles.resolve(TextElem::size).to_pt());
        }
        if styles.has(TextElem::fill)
            && let Paint::Solid(color) = styles.get_ref(TextElem::fill)
        {
            style.color = Some(color.to_hex()[1..7].to_ascii_uppercase());
        }
        text(w, engine, &elem.child, &style, depth + 1);
    } else {
        engine.sink.warn(warning!(c.span(), "unsupported {} in DOCX running text", c.elem().name(); hint: "use static running text or configure page numbering through page(numbering: \"1 / 1\")"));
    }
}

fn field(w: &mut XmlWriter, name: &str, format: &str) {
    let marker = |w: &mut XmlWriter, kind: &str| {
        w.start_element("w:r");
        w.start_element("w:fldChar");
        w.write_attribute("w:fldCharType", kind);
        if kind == "begin" {
            w.write_attribute("w:dirty", "true");
        }
        w.end_element();
        w.end_element();
    };
    marker(w, "begin");
    w.start_element("w:r");
    w.start_element("w:instrText");
    w.write_attribute("xml:space", "preserve");
    w.write_text(&format!(" {name}{format} "));
    w.end_element();
    w.end_element();
    marker(w, "separate");
    run(w, "1", &RunStyle::default(), false);
    marker(w, "end");
}
