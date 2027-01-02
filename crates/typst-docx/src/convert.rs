//! Convert realized Typst content into editable Word document nodes.

use comemo::Track;
use typst_library::World;
use typst_library::diag::{At, SourceResult, bail, warning};
use typst_library::docx::{
    DocxFloatElem, DocxTextboxElem, SectionElem, SectionStart, StyleElem, TemplateElem,
};
use typst_library::engine::Engine;
use typst_library::format::DocumentFormatOptions;
use typst_library::foundations::{
    Content, Context, NativeElement, Packed, Smart, StyleChain,
};
use typst_library::introspection::{
    Counter, Locator, QueryLabelIntrospection, SplitLocator, TagElem,
};
use typst_library::layout::resolve::{CellGrid, Entry};
use typst_library::layout::{
    BlockBody, BlockElem, BoxElem, ColbreakElem, HElem, OuterVAlignment, PageElem,
    PagebreakElem, Size,
};
use typst_library::loading::Load;
use typst_library::math::EquationElem;
use typst_library::model::{
    Destination, DirectLinkElem, DocumentInfo, EnumElem, FigureCaption, FigureElem,
    FigureKind, FootnoteBody, FootnoteElem, HeadingElem, LinkElem, ListElem, Numbering,
    OutlineElem, ParElem, RefElem, RefForm, TableElem, TitleElem,
};
use typst_library::routines::{Arenas, FragmentKind, RealizationKind};
use typst_library::text::{
    self, FontStyle, FontWeight, LinebreakElem, LocalName, RawElem, SmartQuoteElem,
    SmartQuoter, SmartQuotes, SpaceElem, StrikeElem, TextElem, UnderlineElem,
};
use typst_library::visualize::{ImageElem, Paint};
use typst_syntax::{Span, Spanned};

use crate::model::OutlineEntry;
use crate::{Cell, Node, RunStyle};

pub(crate) fn convert(
    engine: &mut Engine,
    content: &Content,
    styles: StyleChain,
    requests: &mut crate::template::Requests,
) -> SourceResult<Vec<Node>> {
    let styles = styles.to_map().outside();
    let styles = StyleChain::new(&styles);
    let mut info = DocumentInfo::default();
    info.populate(styles);
    info.populate_locale(styles);
    let mut options = DocumentFormatOptions::new(&engine.library.formats);
    options.populate(Spanned::detached(styles));
    let mut converter = Converter {
        engine,
        locator: Locator::root().split(),
        quoter: SmartQuoter::new(),
        previous: None,
        in_note: false,
        requests,
    };
    converter.realize(
        content,
        styles,
        RealizationKind::Document { info: &mut info, options: &mut options },
        Format::default(),
    )
}

/// Formatting applied to a subtree in addition to the text style chain.
#[derive(Default, Copy, Clone)]
struct Format {
    heading: bool,
    textbox: bool,
    underline: bool,
    strike: bool,
    code: bool,
    available: Option<typst_library::layout::Abs>,
}

impl Format {
    /// Resolve relative widths against the current table cell, falling
    /// back to the width of a single text column outside tables.
    fn area(self, styles: StyleChain) -> Size {
        let mut area = crate::page::Page::new(styles).area();
        if let Some(width) = self.available {
            area.x = width;
        }
        area
    }
}

struct Converter<'a, 'b> {
    engine: &'a mut Engine<'b>,
    locator: SplitLocator<'static>,
    quoter: SmartQuoter,
    previous: Option<char>,
    in_note: bool,
    requests: &'a mut crate::template::Requests,
}

impl Converter<'_, '_> {
    fn realize(
        &mut self,
        content: &Content,
        styles: StyleChain,
        kind: RealizationKind,
        format: Format,
    ) -> SourceResult<Vec<Node>> {
        self.engine.route.check_layout_depth().at(content.span())?;
        let root = matches!(kind, RealizationKind::Document { .. });
        let arenas = Arenas::default();
        let children = (self.engine.library.routines.realize)(
            kind,
            self.engine,
            &mut self.locator,
            &arenas,
            content,
            styles,
        )?;
        self.engine.route.increase();
        let mut out = vec![];
        let mut sections =
            crate::encode::running::Sections::new(if root { &children } else { &[] });
        let result = children.into_iter().try_for_each(|(child, styles)| {
            if let Some(section) = child.to_packed::<SectionElem>() {
                if !root {
                    bail!(child.span(), "use docx.section at the document root");
                }
                sections.configure(section, styles)?;
                return Ok(());
            }
            if let Some(template) = child.to_packed::<TemplateElem>() {
                if !root || self.requests.source.is_some() {
                    bail!(child.span(), "use docx.template once at the document root");
                }
                let file = Spanned::new(&template.source, child.span())
                    .load(self.engine.world)?;
                self.requests.source = Some(Spanned::new(file.data, child.span()));
                return Ok(());
            }
            if root
                && !child.is::<TagElem>()
                && !child.is::<PagebreakElem>()
                && let Some(section) =
                    sections.start(self.engine, styles, child.span())?
            {
                // Only continuous sections need a separate hard break.
                if let Some(index) = out.iter().rposition(|n| !matches!(n, Node::Tag(_)))
                    && !matches!(&section, Node::Page(s) if s.page.start == Some(SectionStart::Continuous))
                    && matches!(out[index], Node::Pagebreak)
                    && out[..index].iter().any(|n| matches!(n, Node::Page(_)))
                {
                    out.remove(index);
                }
                out.push(section);
            }
            self.handle(child, styles, format, &mut out)
        });
        self.engine.route.decrease();
        result?;
        Ok(out)
    }

    fn fragment(
        &mut self,
        content: &Content,
        styles: StyleChain,
        format: Format,
    ) -> SourceResult<Vec<Node>> {
        self.quoter = SmartQuoter::new();
        self.previous = None;
        self.realize(
            content,
            styles,
            RealizationKind::Fragment { kind: &mut FragmentKind::Block },
            format,
        )
    }

    fn inline(
        &mut self,
        content: &Content,
        styles: StyleChain,
        format: Format,
    ) -> SourceResult<Vec<Node>> {
        self.realize(content, styles, RealizationKind::Par, format)
    }

    fn paragraph(
        &mut self,
        content: &Content,
        styles: StyleChain,
        heading: Option<usize>,
        format: Format,
    ) -> SourceResult<Node> {
        self.quoter = SmartQuoter::new();
        self.previous = None;
        let body = self.inline(
            content,
            styles,
            Format { heading: heading.is_some(), ..format },
        )?;
        Ok(Node::Paragraph { heading, layout: None, body, style: None })
    }

    /// Convert the resolved table grid so explicit cell positions, gutters and
    /// spans follow Typst's own placement rules.
    fn table(
        &mut self,
        grid: &CellGrid,
        styles: StyleChain,
        format: Format,
    ) -> SourceResult<Node> {
        let count = grid.non_gutter_column_count();
        let available = format.area(styles).x;
        let layout = crate::table::TableLayout::new(grid, styles, available);
        let mut rows = Vec::with_capacity(grid.non_gutter_row_count());
        for (y, entries) in grid.entries.chunks(count).enumerate() {
            let mut row = vec![];
            for (x, entry) in entries.iter().enumerate() {
                let (cell, origin, merge) = match entry {
                    Entry::Cell(cell) => {
                        (cell, y, (cell.rowspan.get() > 1).then_some(true))
                    }
                    // Word requires a continuation at the same column on
                    // each subsequent row, with the original span and style.
                    Entry::Merged { parent } if *parent % count == x => (
                        grid.entries[*parent].as_cell().unwrap(),
                        *parent / count,
                        Some(false),
                    ),
                    Entry::Merged { .. } => continue,
                };
                let style =
                    crate::table::CellStyle::new(cell, grid, &layout, x, origin, styles);
                let format = Format { available: Some(style.content_width()), ..format };
                let body = if merge == Some(false) {
                    vec![]
                } else {
                    self.fragment(&cell.body, styles, format)?
                };
                row.push(Cell { style, body, colspan: cell.colspan.get(), merge });
            }
            rows.push(row);
        }
        // Word repeats only a contiguous prefix of header rows.
        let mut headers = 0;
        let step = if grid.has_gutter { 2 } else { 1 };
        for header in &grid.headers {
            if !header.repeated || header.range.start / step != headers {
                break;
            }
            headers = header.range.end.div_ceil(step);
        }
        Ok(Node::Table { headers, layout, rows })
    }

    /// Split out just the counter so a Word SEQ field can be bookmarked
    /// independently of the localized supplement, separator, and rich body.
    fn caption(
        &mut self,
        elem: &Packed<FigureCaption>,
        styles: StyleChain,
        format: Format,
    ) -> SourceResult<Vec<Node>> {
        self.quoter = SmartQuoter::new();
        self.previous = None;
        if !self.in_note
            && let (
                Some(FigureKind::Elem(kind)),
                Some(Some(supplement)),
                Some(Some(numbering @ Numbering::Pattern(pattern))),
                Some(Some(counter)),
                Some(Some(dest)),
                Smart::Custom(separator),
            ) = (
                &elem.kind,
                &elem.supplement,
                &elem.numbering,
                &elem.counter,
                &elem.figure_location,
                elem.separator.get_cloned(styles),
            )
            && (*kind == ImageElem::ELEM || *kind == TableElem::ELEM)
            && let [(prefix, system)] = pattern.pieces.as_slice()
            && prefix.is_empty()
            && system.shorthand() == Some("1")
            && pattern.suffix.is_empty()
        {
            let number =
                counter.display_at(self.engine, *dest, styles, numbering, elem.span());
            let number = self.engine.delay(number);
            let mut prefix = supplement.clone();
            if !prefix.is_empty() {
                prefix += TextElem::packed('\u{a0}');
            }
            let mut body = self.inline(&prefix, styles, format)?;
            let mut runs = self.inline(&number, styles, format)?;
            if let [Node::Text(text, style, _)] = runs.as_slice()
                && text.as_str() == number.plain_text().as_str()
                && let Ok(value) = text.parse::<i32>()
                && value > 0
            {
                body.push(Node::CaptionNumber {
                    dest: *dest,
                    table: *kind == TableElem::ELEM,
                    value,
                    style: style.clone(),
                });
            } else {
                body.append(&mut runs);
            }
            body.extend(self.inline(&(separator + elem.body.clone()), styles, format)?);
            return Ok(body);
        }

        let caption = elem.realize(self.engine, styles);
        let content = self.engine.delay(caption);
        self.inline(&content, styles, format)
    }

    fn handle(
        &mut self,
        child: &Content,
        styles: StyleChain,
        format: Format,
        out: &mut Vec<Node>,
    ) -> SourceResult<()> {
        let span = child.span();
        // Check before normal conversion can flatten an unsupported element
        // into plain text or an image and lose its semantics.
        if format.textbox && !crate::encode::textbox::supported(child, styles) {
            bail!(span, "docx.textbox expects only formatted text and line breaks");
        }
        if let Some(elem) = child.to_packed::<TagElem>() {
            out.push(Node::Tag(elem.tag.clone()));
        } else if let Some(elem) = child.to_packed::<StyleElem>() {
            let id = self.requests.names.len();
            self.requests.names.push(Spanned::new(elem.id.clone(), span));
            let mut kind = FragmentKind::Block;
            let mut nodes = self.realize(
                &elem.body,
                styles,
                RealizationKind::Fragment { kind: &mut kind },
                format,
            )?;
            if matches!(kind, FragmentKind::Inline) {
                out.push(Node::Paragraph {
                    heading: None,
                    layout: None,
                    style: Some(id),
                    body: nodes,
                });
                return Ok(());
            }
            for node in &mut nodes {
                match node {
                    Node::Paragraph { heading: None, style, .. } if style.is_none() => {
                        *style = Some(id);
                    }
                    Node::Tag(_) => {}
                    _ => bail!(span, "docx.style expects plain paragraphs"),
                }
            }
            out.extend(nodes);
        } else if let Some(elem) = child.to_packed::<ParElem>() {
            let previous = out.iter().rev().find(|node| !matches!(node, Node::Tag(_)));
            let consecutive =
                matches!(previous, Some(Node::Paragraph { layout: Some(_), .. }));
            let mut paragraph = self.paragraph(&elem.body, styles, None, format)?;
            if let Node::Paragraph { layout, .. } = &mut paragraph {
                *layout = Some(
                    crate::paragraph::ParagraphLayout::new(elem, styles, consecutive)
                        .at(span)?,
                );
            }
            out.push(paragraph);
        } else if let Some(elem) = child.to_packed::<HeadingElem>() {
            let mut body = elem.body.clone();
            let mut marker = None;
            if let Some(numbering) = elem.numbering.get_ref(styles) {
                let number = Counter::of(HeadingElem::ELEM).display_at(
                    self.engine,
                    elem.location().unwrap(),
                    styles,
                    numbering,
                    span,
                );
                let number = self.engine.delay(number).spanned(span);
                if let Numbering::Pattern(pattern) = numbering
                    && crate::encode::headings::supported(pattern)
                    && elem.outlined.get(styles)
                    && elem.resolve_level(styles).get() <= 9
                {
                    marker = Some(Node::HeadingNumber {
                        dest: elem.location().unwrap(),
                        pattern: pattern.clone(),
                        text: number.plain_text().to_string(),
                    });
                } else {
                    body = number + SpaceElem::shared().clone() + body;
                }
            }
            // The Word TOC field uses built-in heading styles. Keep unlisted
            // headings (including the outline title) out on field refresh.
            let level =
                elem.outlined.get(styles).then(|| elem.resolve_level(styles).get());
            let mut paragraph = self.paragraph(&body, styles, level, format)?;
            if let (Some(marker), Node::Paragraph { body, .. }) = (marker, &mut paragraph)
            {
                body.insert(0, marker);
            }
            out.push(paragraph);
        } else if let Some(elem) = child.to_packed::<OutlineElem>() {
            if let Some(title) = elem.realize_title(styles) {
                out.extend(self.fragment(&title, styles, format)?);
            }
            let depth = if elem.target.get_ref(styles).0 == HeadingElem::ELEM.select() {
                Some(elem.depth.get(styles).map_or(9, |d| d.get().min(9)))
            } else {
                self.engine.sink.warn(warning!(
                    span,
                    "custom outline target exported as a static list of links in DOCX"
                ));
                None
            };
            let mut entries = vec![];
            let context = Context::new(None, Some(styles));
            let tree = elem.realize_tree(self.engine, styles);
            let mut stack = self.engine.delay(tree);
            stack.reverse();
            while let Some(node) = stack.pop() {
                let dest = node.entry.element_location().at(span)?;
                let prefix = node.entry.prefix(self.engine, context.track(), span);
                let mut text = String::new();
                if let Some(prefix) = self.engine.delay(prefix) {
                    text.push_str(&prefix.plain_text());
                    text.push(' ');
                }
                text.push_str(&node.entry.body().at(span)?.plain_text());
                entries.push(OutlineEntry { dest, level: node.level.get(), text });
                stack.extend(node.children.into_iter().rev());
            }
            out.push(Node::Outline { depth, entries });
        } else if let Some(elem) = child.to_packed::<TitleElem>() {
            let body = elem.resolve_body(styles).at(span)?;
            out.push(self.paragraph(&body, styles, None, format)?);
        } else if let Some(elem) = child.to_packed::<PagebreakElem>() {
            if !elem.weak.get(styles) {
                out.push(Node::Pagebreak);
            }
        } else if let Some(elem) = child.to_packed::<ColbreakElem>() {
            // Word handles overflow from the last column. A weak break
            // should not create an empty column at a known boundary.
            if elem.weak.get(styles)
                && matches!(
                    out.iter().rev().find(|n| !matches!(n, Node::Tag(_))),
                    None | Some(Node::Page(_) | Node::Pagebreak | Node::Colbreak)
                )
            {
                return Ok(());
            }
            out.push(if styles.get(PageElem::columns).get() == 1 {
                Node::Pagebreak
            } else {
                Node::Colbreak
            });
        } else if child.is::<LinebreakElem>() {
            self.previous = None;
            out.push(Node::Linebreak);
        } else if let Some(elem) = child.to_packed::<TextElem>() {
            let text = match styles.get(TextElem::case) {
                Some(case) => case.apply(&elem.text),
                None => elem.text.to_string(),
            };
            self.text(out, text, span, styles, format);
        } else if child.is::<SpaceElem>() {
            self.text(out, " ".into(), span, styles, format);
        } else if let Some(elem) = child.to_packed::<HElem>() {
            if !elem.amount.is_zero() {
                self.text(out, " ".into(), span, styles, format);
            }
        } else if let Some(elem) = child.to_packed::<SmartQuoteElem>() {
            let double = elem.double.get(styles);
            let quote = if elem.enabled.get(styles) {
                let quotes = SmartQuotes::get(
                    elem.quotes.get_ref(styles),
                    styles.get(TextElem::lang),
                    styles.get(TextElem::region),
                    elem.alternative.get(styles),
                );
                self.quoter.quote(self.previous, &quotes, double)
            } else {
                SmartQuotes::fallback(double)
            };
            self.text(out, quote.into(), span, styles, format);
        } else if let Some(elem) = child.to_packed::<UnderlineElem>() {
            out.extend(self.inline(
                &elem.body,
                styles,
                Format { underline: true, ..format },
            )?);
        } else if let Some(elem) = child.to_packed::<StrikeElem>() {
            out.extend(self.inline(
                &elem.body,
                styles,
                Format { strike: true, ..format },
            )?);
        } else if let Some(elem) = child.to_packed::<RawElem>() {
            let mut body = vec![];
            let code = Format { code: true, ..format };
            for (i, line) in elem.lines.as_deref().unwrap_or_default().iter().enumerate()
            {
                if i > 0 {
                    body.push(Node::Linebreak);
                }
                body.extend(self.inline(&line.clone().pack(), styles, code)?);
            }
            if elem.block.get(styles) {
                out.push(Node::Paragraph {
                    heading: None,
                    layout: None,
                    style: None,
                    body,
                });
            } else {
                out.extend(body);
            }
        } else if let Some(elem) = child.to_packed::<LinkElem>() {
            let body = self.inline(&elem.body, styles, format)?;
            // Forward references resolve on a later introspection pass.
            let dest = elem.dest.resolve_early(self.engine, span);
            match self.engine.delay(dest.map(Some)) {
                Some(Destination::Url(url)) => {
                    out.push(Node::Link { url: url.into_inner().to_string(), body });
                }
                Some(Destination::Location(dest)) => {
                    out.push(Node::InternalLink { dest, body });
                }
                Some(Destination::Position(_)) => {
                    self.engine
                        .sink
                        .warn(warning!(span, "positional link exported as text in DOCX"));
                    out.extend(body);
                }
                None => out.extend(body),
            }
        } else if let Some(elem) = child.to_packed::<RefElem>() {
            if elem.form.get(styles) == RefForm::Page {
                let target =
                    self.engine.introspect(QueryLabelIntrospection(elem.target, span));
                if let Some(target) = self.engine.delay(target.at(span).map(Some)) {
                    let dest = target.location().unwrap();
                    let sup = elem.supplement.get_ref(styles);
                    let supplement = match &sup.v {
                        Smart::Auto => styles
                            .get_cloned(PageElem::supplement)
                            .unwrap_or_else(|| {
                                Some(TextElem::packed(PageElem::local_name_in(styles)))
                            })
                            .unwrap_or_default(),
                        Smart::Custom(None) => Content::empty(),
                        Smart::Custom(Some(value)) => {
                            value.resolve(self.engine, styles, [target], sup.span)?
                        }
                    };
                    if !supplement.is_empty() {
                        let mut body = self.inline(&supplement, styles, format)?;
                        self.text(&mut body, "\u{a0}".into(), span, styles, format);
                        out.push(Node::InternalLink { dest, body });
                    }
                    // Physical page numbers are only available after Word lays
                    // out the document. Avoid caching a fabricated page number.
                    out.push(Node::Reference {
                        dest,
                        page: true,
                        text: "?".into(),
                        style: RunStyle::default(),
                    });
                }
            } else {
                let content = elem.realize(self.engine, styles);
                let content = self.engine.delay(content);
                out.extend(self.inline(&content, styles, format)?);
            }
        } else if let Some(elem) = child.to_packed::<DirectLinkElem>() {
            let mut body = self.inline(&elem.body, styles, format)?;
            // Keep the localized supplement clickable and outside the field.
            // Only the numeric suffix is replaced when Word updates it.
            if let Some(Node::Text(last, style, _)) = body.last_mut() {
                let start = last.rfind('\u{a0}').map_or(0, |i| i + '\u{a0}'.len_utf8());
                let suffix = &last[start..];
                if !suffix.is_empty()
                    // A nested Chinese reference with a 、 separator must
                    // stay text. Word's REF \t strips internal punctuation too.
                    && suffix.chars().all(|c| {
                        c.is_ascii_digit() || ".一二三四五六七八九十百千万亿".contains(c)
                    })
                {
                    let text = last.split_off(start);
                    let style = style.clone();
                    if last.is_empty() {
                        body.pop();
                    }
                    body.push(Node::Reference {
                        dest: elem.loc,
                        page: false,
                        text,
                        style,
                    });
                }
            }
            out.push(Node::InternalLink { dest: elem.loc, body });
        } else if let Some(elem) = child.to_packed::<DocxTextboxElem>() {
            if self.in_note {
                bail!(span, "docx.textbox is not supported in footnotes");
            }
            let quoter = std::mem::replace(&mut self.quoter, SmartQuoter::new());
            let previous = self.previous.take();
            let body = self.inline(
                &elem.body,
                styles,
                Format { textbox: true, heading: false, ..format },
            )?;
            self.quoter = quoter;
            self.previous = previous;
            out.push(Node::Textbox(crate::encode::textbox::Textbox::new(
                elem, styles, body,
            )?));
        } else if let Some(elem) = child.to_packed::<DocxFloatElem>() {
            if self.in_note {
                bail!(span, "docx.float is not supported in footnotes");
            }
            // Reject unrelated graphics even if the renderer would rasterize
            // them into an image node. Allow whitespace around a single image.
            let mut image = None;
            let mut valid = true;
            elem.body.sequence_recursive_for_each(&mut |item| {
                if !item.is::<SpaceElem>()
                    && (!item.is::<ImageElem>() || image.replace(item).is_some())
                {
                    valid = false;
                }
            });
            let Some(image) = image.filter(|_| valid) else {
                bail!(span, "docx.float expects exactly one image");
            };
            let mut nodes = self.inline(image, styles, format)?;
            let mut anchored = false;
            for node in &mut nodes {
                match node {
                    Node::Tag(_) => {}
                    Node::Image(image) if !anchored => {
                        image.anchor(elem, styles)?;
                        anchored = true;
                    }
                    _ => bail!(span, "docx.float expects exactly one image"),
                }
            }
            if !anchored {
                bail!(span, "docx.float expects exactly one image");
            }
            out.extend(nodes);
        } else if let Some(elem) = child.to_packed::<ImageElem>()
            && let Some(image) = crate::image::image(elem, styles, format.area(styles))
        {
            out.push(Node::Image(image));
        } else if let Some(elem) = child.to_packed::<EquationElem>()
            && crate::math::supported(&elem.body)
        {
            let equation = Node::Equation(elem.body.clone());
            if elem.block.get(styles) {
                out.push(Node::Paragraph {
                    heading: None,
                    layout: None,
                    style: None,
                    body: vec![equation],
                });
            } else {
                out.push(equation);
            }
        } else if crate::fallback::needed(child, styles) {
            let locator = self.locator.next(&span);
            out.push(crate::fallback::render(
                self.engine,
                child,
                styles,
                locator,
                format.area(styles),
            )?);
        } else if let Some(elem) = child.to_packed::<TableElem>() {
            out.push(self.table(elem.grid.as_ref().unwrap(), styles, format)?);
        } else if let Some(elem) = child.to_packed::<ListElem>() {
            let items = elem
                .children
                .iter()
                .map(|item| self.fragment(&item.body, styles, format))
                .collect::<SourceResult<_>>()?;
            out.push(Node::List { ordered: false, items });
        } else if let Some(elem) = child.to_packed::<EnumElem>() {
            let items = elem
                .children
                .iter()
                .map(|item| self.fragment(&item.body, styles, format))
                .collect::<SourceResult<_>>()?;
            out.push(Node::List { ordered: true, items });
        } else if let Some(elem) = child.to_packed::<BoxElem>() {
            if let Some(body) = elem.body.get_ref(styles) {
                out.extend(self.inline(body, styles, format)?);
            }
        } else if let Some(elem) = child.to_packed::<BlockElem>() {
            match elem.body.get_ref(styles) {
                None => {}
                Some(BlockBody::Content(body)) => {
                    out.extend(self.fragment(body, styles, format)?);
                }
                Some(_) => self.engine.sink.warn(warning!(
                    span,
                    "custom layout block was ignored during DOCX export"
                )),
            }
        } else if let Some(elem) = child.to_packed::<FigureElem>() {
            let mut body = elem.body.clone();
            if let Some(caption) = elem.caption.get_cloned(styles) {
                body = match caption.position.get(styles) {
                    OuterVAlignment::Top => caption.pack() + body,
                    OuterVAlignment::Bottom => body + caption.pack(),
                };
            }
            out.extend(self.fragment(&body, styles, format)?);
        } else if let Some(elem) = child.to_packed::<FigureCaption>() {
            let body = self.caption(elem, styles, format)?;
            let id = self.requests.names.len();
            self.requests.names.push(Spanned::new("Caption".into(), span));
            out.push(Node::Paragraph {
                heading: None,
                layout: None,
                body,
                style: Some(id),
            });
        } else if let Some(elem) = child.to_packed::<FootnoteElem>() {
            match &elem.body {
                FootnoteBody::Content(body) => {
                    if self.in_note {
                        bail!(span, "DOCX does not support nested footnotes");
                    }
                    if elem.numbering.get_ref(styles)
                        != StyleChain::default().get_ref(FootnoteElem::numbering)
                    {
                        self.engine.sink.warn(warning!(
                            span,
                            "DOCX uses automatic decimal footnote numbering"
                        ));
                    }
                    // The note is a separate text stream. Quotes inside the note
                    // must not affect a surrounding quotation in the main story.
                    let quoter = std::mem::replace(&mut self.quoter, SmartQuoter::new());
                    let previous = self.previous;
                    self.in_note = true;
                    let body = self.fragment(body, styles, Format::default())?;
                    self.in_note = false;
                    self.quoter = quoter;
                    self.previous = previous;
                    out.push(Node::Footnote { label: elem.label(), body });
                }
                FootnoteBody::Reference(target) => {
                    out.push(Node::NoteRef { target: *target, span });
                }
            }
        } else {
            let text = child.plain_text();
            if text.is_empty() {
                self.engine.sink.warn(warning!(
                    span,
                    "{} was ignored during DOCX export",
                    child.elem().name()
                ));
            } else {
                self.engine.sink.warn(warning!(
                    span,
                    "{} exported as plain text in DOCX",
                    child.elem().name()
                ));
                self.text(out, text.to_string(), span, styles, format);
            }
        }
        Ok(())
    }

    fn text(
        &mut self,
        out: &mut Vec<Node>,
        text: String,
        span: Span,
        styles: StyleChain,
        format: Format,
    ) {
        if text.is_empty() {
            return;
        }
        self.previous = text.chars().next_back();
        let variant = text::variant(styles);
        // Built-in heading sizes are detached show-set properties. Let Word's
        // heading style control these, but keep explicit Typst overrides.
        let size = styles.entries().find(|entry| {
            entry
                .property()
                .is_some_and(|prop| prop.is(TextElem::ELEM, TextElem::size.index()))
        });
        let mut style = RunStyle {
            bold: variant.weight >= FontWeight::SEMIBOLD,
            italic: variant.style != FontStyle::Normal,
            underline: format.underline,
            strike: format.strike,
            code: format.code,
            size_pt: size
                .filter(|entry| !format.heading || !entry.span().is_detached())
                .map(|_| styles.resolve(TextElem::size).to_pt()),
            color: match styles.get_ref(TextElem::fill) {
                Paint::Solid(color) if styles.has(TextElem::fill) => {
                    Some(color.to_hex()[1..7].to_ascii_uppercase())
                }
                _ => None,
            },
            ..RunStyle::default()
        };
        apply_fonts(&mut style, styles, self.engine);
        if let Some(Node::Text(previous, previous_style, spans)) = out.last_mut()
            && *previous_style == style
        {
            let start = previous.len();
            previous.push_str(&text);
            spans.push((start..previous.len(), span));
        } else {
            let spans = vec![(0..text.len(), span)];
            out.push(Node::Text(text, style, spans));
        }
    }
}

/// Map a Typst fallback list to Word's script-specific font slots. Use
/// representative characters because each slot can hold only one family.
pub(crate) fn apply_fonts(style: &mut RunStyle, styles: StyleChain, engine: &Engine) {
    if styles.has(TextElem::tracking) {
        let twips = styles.resolve(TextElem::tracking).to_pt() * 20.;
        style.tracking_twips = Some(twips.round().clamp(-31680., 31680.) as i16);
    }
    if !styles.has(TextElem::font) {
        return;
    }
    let families = &styles.get_ref(TextElem::font).0;
    let Some(first) = families.first() else { return };
    let latin = families
        .iter()
        .find(|family| family.covers().is_none_or(|regex| regex.is_match("A")))
        .unwrap_or(first);
    style.font = Some(latin.as_str().to_owned());
    style.east_asian_font = None;
    if families.len() == 1 {
        return;
    }

    // The recipient may have fonts absent on the build host. If no matching
    // face is installed, prefer the next unrestricted family after Latin.
    let book = engine.world.book();
    let variant = text::variant(styles);
    let mut fallback = None;
    let east = families
        .iter()
        .find(|family| {
            if family.covers().is_some_and(|regex| !regex.is_match("中")) {
                return false;
            }
            if let Some(info) =
                book.select(family.as_str(), variant).and_then(|id| book.info(id))
            {
                return info.coverage.contains('中' as u32);
            }
            if family.as_str() != latin.as_str() && fallback.is_none() {
                fallback = Some(*family);
            }
            false
        })
        .or(fallback);
    if let Some(family) = east.filter(|family| family.as_str() != latin.as_str()) {
        style.east_asian_font = Some(family.as_str().to_owned());
    }
}
