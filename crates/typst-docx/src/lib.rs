//! Native, editable `WordprocessingML` export for Typst.

mod convert;
mod encode;
mod fallback;
mod image;
mod introspect;
mod math;
mod model;
mod page;
mod table;

use typst_library::diag::SourceResult;
use typst_library::engine::Engine;
use typst_library::foundations::{Content, NativeRuleMap, Output, StyleChain, Target};
use typst_library::introspection::Introspector;
use typst_library::layout::{AlignElem, BlockElem};
use typst_library::model::{EmphElem, QuoteElem, RefElem, StrongElem, TableCell};
use typst_library::text::{ItalicToggle, RawLine, SpaceElem, TextElem, WeightDelta};

use self::introspect::DocxIntrospector;
use self::model::{Cell, Node, RunStyle};

/// An editable document before serialization. Pagination is left to the reader.
pub struct DocxDocument {
    nodes: Vec<Node>,
    introspector: DocxIntrospector,
}

impl Output for DocxDocument {
    fn target() -> Target {
        Target::Docx
    }

    fn create(
        engine: &mut Engine,
        content: &Content,
        styles: StyleChain,
    ) -> SourceResult<Self> {
        let nodes = convert::convert(engine, content, styles)?;
        let introspector = DocxIntrospector::new(&nodes);
        Ok(Self { nodes, introspector })
    }

    fn introspector(&self) -> &dyn Introspector {
        &self.introspector
    }
}

/// Write a compiled document as an Office Open XML package.
pub fn docx(document: &DocxDocument) -> SourceResult<Vec<u8>> {
    encode::encode(&document.nodes)
}

/// Register transformations that preserve the semantic structure of the document.
pub fn register(rules: &mut NativeRuleMap) {
    use Target::Docx;
    rules.register::<StrongElem>(Docx, |elem, _, styles| {
        Ok(elem
            .body
            .clone()
            .set(TextElem::delta, WeightDelta(elem.delta.get(styles))))
    });
    rules.register::<EmphElem>(Docx, |elem, _, _| {
        Ok(elem.body.clone().set(TextElem::emph, ItalicToggle(true)))
    });
    rules.register::<AlignElem>(Docx, |elem, _, styles| {
        Ok(elem.body.clone().aligned(elem.alignment.get(styles)))
    });
    rules.register::<RefElem>(Docx, |elem, engine, styles| elem.realize(engine, styles));
    rules.register::<TableCell>(Docx, |elem, _, _| Ok(elem.body.clone()));
    rules.register::<RawLine>(Docx, |elem, _, _| Ok(elem.body.clone()));
    rules.register::<QuoteElem>(Docx, |elem, _, styles| {
        let block = elem.block.get(styles);
        let mut body = elem.body.clone();
        if elem.quotes.get(styles).unwrap_or(!block) {
            body = QuoteElem::quoted(body, styles);
        }
        if let Some(attribution) = elem.attribution.get_ref(styles) {
            body += SpaceElem::shared().clone();
            body += attribution.realize(elem.span());
        }
        if block {
            body = BlockElem::packed(body).spanned(elem.span());
        }
        Ok(body)
    });
}
