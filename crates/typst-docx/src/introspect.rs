use std::num::NonZeroUsize;

use ecow::{EcoString, EcoVec};
use typst_library::diag::StrResult;
use typst_library::foundations::{Content, Label, Selector};
use typst_library::introspection::{
    DocumentPosition, ElementIntrospector, ElementIntrospectorBuilder, Introspector,
    Location,
};
use typst_library::model::Numbering;
use typst_syntax::VirtualPath;

use crate::Node;

/// Track elements in reading order. Word computes physical positions on open.
pub(crate) struct DocxIntrospector {
    elements: ElementIntrospector<()>,
}

impl DocxIntrospector {
    pub fn new(nodes: &[Node]) -> Self {
        fn visit(builder: &mut ElementIntrospectorBuilder<()>, nodes: &[Node]) {
            for node in nodes {
                match node {
                    Node::Tag(tag) => builder.discover_tag(tag, ()),
                    Node::Table { rows, .. } => {
                        for cell in rows.iter().flatten() {
                            visit(builder, &cell.body);
                        }
                    }
                    Node::Footnote { body, .. }
                    | Node::Paragraph { body, .. }
                    | Node::Link { body, .. }
                    | Node::InternalLink { body, .. } => visit(builder, body),
                    Node::List { items, .. } => {
                        for item in items {
                            visit(builder, item);
                        }
                    }
                    Node::Page(_)
                    | Node::Outline { .. }
                    | Node::Textbox(_)
                    | Node::Image(_)
                    | Node::Equation(_)
                    | Node::Text(..)
                    | Node::CaptionNumber { .. }
                    | Node::HeadingNumber { .. }
                    | Node::Reference { .. }
                    | Node::NoteRef { .. }
                    | Node::Linebreak
                    | Node::Colbreak
                    | Node::Pagebreak => {}
                }
            }
        }
        let mut builder = ElementIntrospectorBuilder::default();
        visit(&mut builder, nodes);
        Self { elements: builder.finalize() }
    }
}

impl Introspector for DocxIntrospector {
    fn query(&self, selector: &Selector) -> EcoVec<Content> {
        self.elements.query(selector)
    }

    fn query_first(&self, selector: &Selector) -> Option<Content> {
        self.elements.query_first(selector)
    }

    fn query_unique(&self, selector: &Selector) -> StrResult<Content> {
        self.elements.query_unique(selector)
    }

    fn query_label(&self, label: Label) -> StrResult<&Content> {
        self.elements.query_label(label)
    }

    fn query_labelled(&self) -> EcoVec<Content> {
        self.elements.query_labelled()
    }

    fn query_count_before(&self, selector: &Selector, end: Location) -> usize {
        self.elements.query_count_before(selector, end)
    }

    fn label_count(&self, label: Label) -> usize {
        self.elements.label_count(label)
    }

    fn locator(&self, key: u128, base: Location) -> Option<Location> {
        self.elements.locator(key, base)
    }

    fn pages(&self, _: Location) -> Option<NonZeroUsize> {
        None
    }

    fn page(&self, _: Location) -> Option<NonZeroUsize> {
        None
    }

    fn position(&self, _: Location) -> Option<DocumentPosition> {
        None
    }

    fn page_numbering(&self, _: Location) -> Option<&Numbering> {
        None
    }

    fn page_supplement(&self, _: Location) -> Option<&Content> {
        None
    }

    fn anchor(&self, _: Location) -> Option<&EcoString> {
        None
    }

    fn document(&self, _: Location) -> Option<Location> {
        None
    }

    fn path(&self, _: Location) -> Option<&VirtualPath> {
        None
    }
}
