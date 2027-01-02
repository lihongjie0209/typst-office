//! Editable `WordprocessingShape` text boxes with fixed physical dimensions.

use typst_library::diag::{SourceResult, bail};
use typst_library::docx::DocxTextboxElem;
use typst_library::foundations::{Content, Packed, Resolve, StyleChain};
use typst_library::introspection::{Tag, TagElem};
use typst_library::layout::Length;
use typst_library::model::{EmphElem, StrongElem};
use typst_library::text::{
    LinebreakElem, RawElem, SmartQuoteElem, SpaceElem, StrikeElem, TextElem,
    UnderlineElem,
};
use xmlwriter::XmlWriter;

use super::{Node, RunStyle, empty, run};
use crate::image::{Anchor, DRAWING, WP};

const WPS: &str = "http://schemas.microsoft.com/office/word/2010/wordprocessingShape";

#[derive(Debug, Clone)]
pub(crate) struct Textbox {
    anchor: Anchor,
    width: u32,
    height: u32,
    pub(crate) runs: Vec<(String, RunStyle, crate::model::TextSpans)>,
}

/// Called after Typst has applied inline show rules, including strong and emph.
pub(crate) fn supported(child: &Content, styles: StyleChain) -> bool {
    child.is::<TextElem>()
        || child.is::<SpaceElem>()
        || child.is::<LinebreakElem>()
        || child.is::<SmartQuoteElem>()
        || child.is::<UnderlineElem>()
        || child.is::<StrikeElem>()
        || child
            .to_packed::<RawElem>()
            .is_some_and(|elem| !elem.block.get(styles))
        || child.to_packed::<TagElem>().is_some_and(|elem| match &elem.tag {
            Tag::Start(content, flags) if flags.introspectable => {
                content.is::<StrongElem>()
                    || content.is::<EmphElem>()
                    || content.is::<UnderlineElem>()
                    || content.is::<StrikeElem>()
                    || content.is::<RawElem>()
            }
            _ => true,
        })
}

impl Textbox {
    pub(crate) fn new(
        elem: &Packed<DocxTextboxElem>,
        styles: StyleChain,
        body: Vec<Node>,
    ) -> SourceResult<Self> {
        let dimension = |length: Length| -> SourceResult<u32> {
            let emu = (length.resolve(styles).to_pt() * 12_700.).round();
            if !(1.0..=i32::MAX as f64).contains(&emu) {
                bail!(
                    elem.span(),
                    "docx.textbox dimensions must be positive and within the Word coordinate range"
                );
            }
            Ok(emu as u32)
        };
        let mut runs = vec![];
        for node in body {
            match node {
                Node::Text(text, style, spans) => runs.push((text, style, spans)),
                Node::Linebreak => runs.push(("\n".into(), RunStyle::default(), vec![])),
                Node::Tag(_) => {}
                _ => bail!(
                    elem.span(),
                    "docx.textbox expects only formatted text and line breaks"
                ),
            }
        }
        Ok(Self {
            anchor: Anchor::new(
                elem.x.get(styles),
                elem.y.get(styles),
                elem.wrap.get(styles),
                styles,
                elem.span(),
                "docx.textbox",
            )?,
            width: dimension(elem.width.get(styles))?,
            height: dimension(elem.height.get(styles))?,
            runs,
        })
    }

    pub(super) fn write(&self, w: &mut XmlWriter, id: usize) {
        let extent = |w: &mut XmlWriter, name: &str| {
            w.start_element(name);
            w.write_attribute("cx", &self.width);
            w.write_attribute("cy", &self.height);
            w.end_element();
        };
        w.start_element("w:drawing");
        w.write_attribute("xmlns:wp", WP);
        w.write_attribute("xmlns:a", DRAWING);
        w.write_attribute("xmlns:wps", WPS);
        self.anchor.start(w, id);
        extent(w, "wp:extent");
        self.anchor.wrapping(w);
        w.start_element("wp:docPr");
        w.write_attribute("id", &id);
        w.write_attribute_fmt("name", format_args!("Text Box {id}"));
        w.end_element();

        w.start_element("a:graphic");
        w.start_element("a:graphicData");
        w.write_attribute("uri", WPS);
        w.start_element("wps:wsp");
        w.start_element("wps:cNvSpPr");
        w.write_attribute("txBox", "1");
        w.end_element();

        w.start_element("wps:spPr");
        w.start_element("a:xfrm");
        w.start_element("a:off");
        w.write_attribute("x", "0");
        w.write_attribute("y", "0");
        w.end_element();
        extent(w, "a:ext");
        w.end_element();
        w.start_element("a:prstGeom");
        w.write_attribute("prst", "rect");
        empty(w, "a:avLst");
        w.end_element();
        empty(w, "a:noFill");
        w.start_element("a:ln");
        empty(w, "a:noFill");
        w.end_element();
        w.end_element(); // wps:spPr

        w.start_element("wps:txbx");
        w.start_element("w:txbxContent");
        w.start_element("w:p");
        for (text, style, _) in &self.runs {
            run(w, text, style, false);
        }
        w.end_element();
        w.end_element();
        w.end_element();
        w.start_element("wps:bodyPr");
        for inset in ["lIns", "rIns", "tIns", "bIns"] {
            w.write_attribute(inset, "0");
        }
        empty(w, "a:noAutofit");
        w.end_element();
        w.end_element(); // wps:wsp
        w.end_element(); // a:graphicData
        w.end_element(); // a:graphic
        w.end_element(); // wp:anchor
        w.end_element(); // w:drawing
    }
}
