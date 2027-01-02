//! Native, editable `WordprocessingML` export for Typst.

mod convert;
mod encode;
mod fallback;
mod image;
mod introspect;
mod math;
mod model;
mod page;
mod paragraph;
mod table;
mod template;

use typst_library::diag::SourceResult;
use typst_library::engine::Engine;
use typst_library::foundations::{Content, NativeRuleMap, Output, StyleChain, Target};
use typst_library::introspection::Introspector;
use typst_library::layout::{AlignElem, BlockElem};
use typst_library::model::{EmphElem, QuoteElem, StrongElem, TableCell};
use typst_library::text::{ItalicToggle, RawLine, SpaceElem, TextElem, WeightDelta};

use self::introspect::DocxIntrospector;
use self::model::{Cell, Node, RunStyle};

/// An editable document before serialization. Pagination is left to the reader.
pub struct DocxDocument {
    nodes: Vec<Node>,
    introspector: DocxIntrospector,
    styles: template::Requests,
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
        let mut requests = template::Requests::default();
        let nodes = convert::convert(engine, content, styles, &mut requests)?;
        let introspector = DocxIntrospector::new(&nodes);
        Ok(Self { nodes, introspector, styles: requests })
    }

    fn introspector(&self) -> &dyn Introspector {
        &self.introspector
    }
}

/// Write a compiled document as an Office Open XML package.
pub fn docx(document: &DocxDocument) -> SourceResult<Vec<u8>> {
    encode::encode(document, None)
}

/// Export a document using styles imported from an existing DOCX package.
/// The template's body, media and relationships are excluded.
pub fn docx_with_template(
    document: &DocxDocument,
    template: &[u8],
) -> SourceResult<Vec<u8>> {
    encode::encode(document, Some(template))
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

impl DocxDocument {
    /// Return up to `limit` non-blank source fragments in document order.
    /// The viewer determines their final positions after Word pagination.
    pub fn preview_text(&self, limit: usize) -> Vec<(&str, typst_syntax::Span)> {
        let mut text = PreviewText { limit, fragments: vec![] };
        text.visit(&self.nodes);
        text.fragments
    }
}

struct PreviewText<'a> {
    limit: usize,
    fragments: Vec<(&'a str, typst_syntax::Span)>,
}

impl<'a> PreviewText<'a> {
    fn visit(&mut self, nodes: &'a [Node]) {
        for node in nodes {
            if self.fragments.len() >= self.limit {
                break;
            }
            match node {
                Node::Text(text, _, spans) => self.run(text, spans),
                Node::Textbox(textbox) => {
                    for (text, _, spans) in &textbox.runs {
                        self.run(text, spans);
                    }
                }
                Node::Paragraph { body, .. }
                | Node::Link { body, .. }
                | Node::InternalLink { body, .. }
                | Node::Footnote { body, .. } => self.visit(body),
                Node::List { items, .. } => {
                    for item in items {
                        self.visit(item);
                    }
                }
                Node::Table { rows, .. } => {
                    for cell in rows.iter().flatten() {
                        self.visit(&cell.body);
                    }
                }
                _ => {}
            }
        }
    }

    fn run(&mut self, text: &'a str, spans: &model::TextSpans) {
        for (range, span) in spans {
            if self.fragments.len() >= self.limit {
                break;
            }
            // Reference fields can consume the numeric suffix of a merged run.
            if !span.is_detached()
                && let Some(fragment) = text.get(range.start..range.end.min(text.len()))
                && !fragment.trim().is_empty()
            {
                self.fragments.push((fragment, *span));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use typst_syntax::{FileId, Source, Span};

    use super::*;

    #[test]
    fn preview_preserves_merged_fragments_and_skips_reference_suffix() {
        let source = Source::new(FileId::new_for_test("preview.typ"), "中文 *word*");
        let first = source.root().children().next().unwrap().span();
        let last = source.root().children().next_back().unwrap().span();
        let nodes = vec![Node::Paragraph {
            heading: None,
            layout: None,
            style: None,
            body: vec![Node::Text(
                "中文 word".into(),
                RunStyle::default(),
                vec![(0..6, first), (6..7, Span::detached()), (7..12, last)],
            )],
        }];
        let mut preview = PreviewText { limit: 2, fragments: vec![] };
        preview.visit(&nodes);
        assert_eq!(preview.fragments, [("中文", first), ("word", last)]);
        preview.visit(&nodes);
        assert_eq!(preview.fragments.len(), 2);
    }
}
