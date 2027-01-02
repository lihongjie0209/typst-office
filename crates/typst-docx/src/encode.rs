//! Serialize semantic document nodes into a `WordprocessingML` package.

mod captions;
pub(crate) mod headings;
mod notes;
pub(crate) mod running;
pub(crate) mod textbox;

use std::collections::HashMap;
use std::fmt::Display;
use std::io::{Cursor, Write};

use typst_library::diag::{At, SourceResult};
use typst_library::introspection::{Location, Tag};
use typst_syntax::Span;
use xmlwriter::{Indent, Options, XmlWriter};
use zip::result::ZipResult;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use crate::model::OutlineEntry;
use crate::{Cell, Node, RunStyle};

const WORD: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const PACKAGE: &str = "http://schemas.openxmlformats.org/package/2006/relationships";

pub(crate) fn encode(
    document: &crate::DocxDocument,
    template: Option<&[u8]>,
) -> SourceResult<Vec<u8>> {
    let nodes = &document.nodes;
    let (notes, entries) = notes::Notes::collect(nodes)?;
    let (styles, style_ids) = document.styles.resolve(template, styles())?;
    package(nodes, notes, &entries, styles, style_ids)
        .map_err(|err| format!("failed to write DOCX package ({err})"))
        .at(Span::detached())
}

fn package(
    nodes: &[Node],
    notes: notes::Notes,
    entries: &[&[Node]],
    styles: String,
    style_ids: Vec<String>,
) -> ZipResult<Vec<u8>> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let mut part = |name: &str, content: String| -> ZipResult<()> {
        // Give all parts a fixed timestamp for reproducible output.
        let options = SimpleFileOptions::default()
            .last_modified_time(zip::DateTime::default())
            .compression_method(CompressionMethod::Deflated);
        zip.start_file(name, options)?;
        zip.write_all(content.as_bytes())?;
        Ok(())
    };

    let mut root = xml("Relationships", PACKAGE);
    relationship(&mut root, "document", "officeDocument", "word/document.xml");
    part("[Content_Types].xml", content_types(nodes, !entries.is_empty()))?;
    part("_rels/.rels", root.end_document())?;
    part("word/styles.xml", styles)?;
    // Word assumes a legacy layout engine when this setting is absent.
    let mut settings = xml("w:settings", WORD);
    if nodes
        .iter()
        .any(|node| matches!(node, Node::Page(s) if s.page.even_pages))
    {
        empty(&mut settings, "w:evenAndOddHeaders");
    }
    settings.start_element("w:compat");
    settings.start_element("w:compatSetting");
    settings.write_attribute("w:name", "compatibilityMode");
    settings.write_attribute("w:uri", "http://schemas.microsoft.com/office/word");
    settings.write_attribute("w:val", "15");
    settings.end_element();
    settings.end_element();
    part("word/settings.xml", settings.end_document())?;

    let mut body = Body {
        doc: xml("w:document", WORD),
        rels: xml("Relationships", PACKAGE),
        lists: vec![],
        style_ids,
        captions: captions::Captions::collect(nodes),
        headings: headings::Headings::collect(nodes),
        bookmarks: HashMap::new(),
        links: 0,
        images: vec![],
        drawings: 0,
        page: None,
        paragraph: false,
        needs_paragraph: true,
        notes,
        cell_alignment: None,
        keep_row_with_next: false,
    };
    relationship(&mut body.rels, "settings", "settings", "settings.xml");
    relationship(&mut body.rels, "styles", "styles", "styles.xml");
    relationship(&mut body.rels, "numbering", "numbering", "numbering.xml");
    body.doc.write_attribute("xmlns:r", REL);
    body.doc.write_attribute(
        "xmlns:m",
        "http://schemas.openxmlformats.org/officeDocument/2006/math",
    );
    for (kind, id, content) in running::parts(nodes) {
        let name = format!("{id}.xml");
        relationship(&mut body.rels, &id, kind, &name);
        part(&format!("word/{name}"), content.to_owned())?;
    }
    body.doc.start_element("w:body");
    body.blocks(nodes, None);
    if let Some(page) = body.page {
        page.write(&mut body.doc);
    }
    if let Some(notes) = body.footnotes(entries) {
        relationship(&mut body.rels, "footnotes", "footnotes", "footnotes.xml");
        part("word/footnotes.xml", notes.xml)?;
        if let Some(rels) = notes.rels {
            part("word/_rels/footnotes.xml.rels", rels)?;
        }
    }
    part("word/document.xml", body.doc.end_document())?;
    part("word/_rels/document.xml.rels", body.rels.end_document())?;
    part("word/numbering.xml", numbering(&body.lists, &body.headings))?;
    for (i, image) in body.images.iter().enumerate() {
        zip.start_file(
            format!("word/media/image{}.{}", i + 1, image.extension),
            SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
        )?;
        zip.write_all(&image.data)?;
    }
    Ok(zip.finish()?.into_inner())
}

fn xml(root: &str, namespace: &str) -> XmlWriter {
    let mut w = XmlWriter::new(Options { indent: Indent::None, ..Options::default() });
    w.write_declaration();
    w.start_element(root);
    w.write_attribute(if namespace == WORD { "xmlns:w" } else { "xmlns" }, namespace);
    w
}

fn content_types(nodes: &[Node], has_notes: bool) -> String {
    let mut w =
        xml("Types", "http://schemas.openxmlformats.org/package/2006/content-types");
    w.start_element("Default");
    w.write_attribute("Extension", "rels");
    w.write_attribute(
        "ContentType",
        "application/vnd.openxmlformats-package.relationships+xml",
    );
    w.end_element();
    for extension in ["png", "jpeg"] {
        w.start_element("Default");
        w.write_attribute("Extension", extension);
        w.write_attribute_fmt("ContentType", format_args!("image/{extension}"));
        w.end_element();
    }
    for (kind, id, _) in running::parts(nodes) {
        w.start_element("Override");
        w.write_attribute_fmt("PartName", format_args!("/word/{id}.xml"));
        w.write_attribute_fmt("ContentType", format_args!("application/vnd.openxmlformats-officedocument.wordprocessingml.{kind}+xml"));
        w.end_element();
    }
    for (name, kind) in [
        ("document", "document.main"),
        ("styles", "styles"),
        ("settings", "settings"),
        ("numbering", "numbering"),
    ] {
        w.start_element("Override");
        w.write_attribute_fmt("PartName", format_args!("/word/{name}.xml"));
        w.write_attribute_fmt("ContentType", format_args!("application/vnd.openxmlformats-officedocument.wordprocessingml.{kind}+xml"));
        w.end_element();
    }
    if has_notes {
        w.start_element("Override");
        w.write_attribute("PartName", "/word/footnotes.xml");
        w.write_attribute("ContentType", "application/vnd.openxmlformats-officedocument.wordprocessingml.footnotes+xml");
        w.end_element();
    }
    w.end_document()
}

fn relationship(w: &mut XmlWriter, id: &str, kind: &str, target: &str) {
    w.start_element("Relationship");
    w.write_attribute("Id", id);
    w.write_attribute_fmt("Type", format_args!("{REL}/{kind}"));
    w.write_attribute("Target", &escape(target));
    if kind == "hyperlink" {
        w.write_attribute("TargetMode", "External");
    }
    w.end_element();
}

/// XML 1.0 disallows most control characters. xmlwriter only escapes '<' in
/// text and quotes in attributes. Escape the other metacharacters explicitly.
pub(crate) fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\t' | '\r' | '\n' => out.push(c),
            '\0'..='\u{1f}' | '\u{fffe}' | '\u{ffff}' => out.push('\u{fffd}'),
            _ => out.push(c),
        }
    }
    out
}

fn empty(w: &mut XmlWriter, name: &str) {
    w.start_element(name);
    w.end_element();
}

fn val(w: &mut XmlWriter, name: &str, value: impl Display) {
    w.start_element(name);
    w.write_attribute("w:val", &value);
    w.end_element();
}

fn styles() -> String {
    let mut w = xml("w:styles", WORD);
    w.start_element("w:style");
    w.write_attribute("w:type", "paragraph");
    w.write_attribute("w:default", "1");
    w.write_attribute("w:styleId", "Normal");
    val(&mut w, "w:name", "Normal");
    empty(&mut w, "w:qFormat");
    w.end_element();

    w.start_element("w:style");
    w.write_attribute("w:type", "paragraph");
    w.write_attribute("w:styleId", "Caption");
    val(&mut w, "w:name", "caption");
    val(&mut w, "w:basedOn", "Normal");
    val(&mut w, "w:next", "Normal");
    empty(&mut w, "w:qFormat");
    w.start_element("w:pPr");
    empty(&mut w, "w:keepLines");
    val(&mut w, "w:jc", "center");
    w.end_element();
    w.end_element();

    notes::styles(&mut w);
    for level in 1..=9 {
        w.start_element("w:style");
        w.write_attribute("w:type", "paragraph");
        w.write_attribute_fmt("w:styleId", format_args!("Heading{level}"));
        val(&mut w, "w:name", format_args!("heading {level}"));
        val(&mut w, "w:basedOn", "Normal");
        val(&mut w, "w:next", "Normal");
        empty(&mut w, "w:qFormat");
        w.start_element("w:pPr");
        empty(&mut w, "w:keepNext");
        empty(&mut w, "w:keepLines");
        w.start_element("w:spacing");
        w.write_attribute("w:before", "240");
        w.write_attribute("w:after", "120");
        w.end_element();
        val(&mut w, "w:outlineLvl", level - 1);
        w.end_element();
        w.start_element("w:rPr");
        empty(&mut w, "w:b");
        val(&mut w, "w:sz", (40 - level * 4).max(22));
        w.end_element();
        w.end_element();
    }
    w.end_document()
}

/// Each list gets its own numbering instance so that consecutive lists restart.
/// Instances share the two nine-level abstract definitions.
fn numbering(lists: &[bool], headings: &headings::Headings) -> String {
    let mut w = xml("w:numbering", WORD);
    for ordered in [false, true] {
        w.start_element("w:abstractNum");
        w.write_attribute("w:abstractNumId", &u8::from(ordered));
        val(&mut w, "w:multiLevelType", "multilevel");
        for level in 0..9 {
            w.start_element("w:lvl");
            w.write_attribute("w:ilvl", &level);
            val(&mut w, "w:start", 1);
            val(&mut w, "w:numFmt", if ordered { "decimal" } else { "bullet" });
            if ordered {
                val(&mut w, "w:lvlText", format_args!("%{}.", level + 1));
            } else {
                val(&mut w, "w:lvlText", "•");
            }
            val(&mut w, "w:lvlJc", "left");
            w.start_element("w:pPr");
            w.start_element("w:ind");
            w.write_attribute("w:left", &(720 * (level + 1)));
            w.write_attribute("w:hanging", "360");
            w.end_element();
            w.end_element();
            w.end_element();
        }
        w.end_element();
    }
    headings.write(&mut w);
    for (i, &ordered) in lists.iter().enumerate() {
        w.start_element("w:num");
        w.write_attribute("w:numId", &(i + 2));
        val(&mut w, "w:abstractNumId", u8::from(ordered));
        w.end_element();
    }
    w.end_document()
}

/// Word bookmark names must start with a letter, contain no spaces and
/// fit within forty characters. Never use user-supplied labels verbatim.
fn anchor(id: usize) -> String {
    format!("Ty{id}")
}

#[derive(Copy, Clone)]
enum Hyperlink<'a> {
    External(&'a str),
    Internal(usize),
}

impl Hyperlink<'_> {
    fn start(self, w: &mut XmlWriter) {
        w.start_element("w:hyperlink");
        match self {
            Self::External(id) => w.write_attribute("r:id", id),
            Self::Internal(loc) => w.write_attribute("w:anchor", &anchor(loc)),
        }
    }
}

fn field_char(w: &mut XmlWriter, kind: &str) {
    w.start_element("w:r");
    w.start_element("w:fldChar");
    w.write_attribute("w:fldCharType", kind);
    if kind == "begin" {
        w.write_attribute("w:dirty", "true");
    }
    w.end_element();
    w.end_element();
}

/// Paragraphs may be explicit or implicit (e.g. inline list items). Open an
/// implicit one at the first run and close it before the next block.
struct Body {
    doc: XmlWriter,
    rels: XmlWriter,
    lists: Vec<bool>,
    style_ids: Vec<String>,
    captions: captions::Captions,
    headings: headings::Headings,
    bookmarks: HashMap<Location, usize>,
    links: usize,
    images: Vec<crate::image::Image>,
    drawings: usize,
    page: Option<crate::page::Page>,
    paragraph: bool,
    needs_paragraph: bool,
    notes: notes::Notes,
    cell_alignment: Option<&'static str>,
    keep_row_with_next: bool,
}

impl Body {
    /// Assign a stable serial on first use, including forward references.
    /// Typst location hashes are only meaningful within one compilation.
    fn bookmark(&mut self, loc: Location) -> usize {
        let next = self.bookmarks.len() + 1;
        *self.bookmarks.entry(loc).or_insert(next)
    }

    /// Both the document body and each table cell should end with a paragraph,
    /// including empty cells and cells ending in a nested table.
    fn blocks(&mut self, nodes: &[Node], link: Option<Hyperlink<'_>>) {
        self.needs_paragraph = true;
        self.emit(nodes, 0, &mut None, link);
        if self.needs_paragraph {
            self.paragraph(None, 0, &mut None);
        }
        self.finish_paragraph();
    }

    fn emit(
        &mut self,
        nodes: &[Node],
        depth: usize,
        number: &mut Option<usize>,
        link: Option<Hyperlink<'_>>,
    ) {
        for node in nodes {
            match node {
                Node::Tag(tag) => {
                    if let Tag::Start(_, flags) = tag
                        && flags.introspectable
                        && !self.headings.contains(tag.location())
                        && !self.captions.contains(tag.location())
                    {
                        // A point bookmark works for both inline and block
                        // targets and cannot cross paragraph or cell boundaries.
                        let id = self.bookmark_start(tag.location());
                        self.bookmark_end(id);
                    }
                }
                Node::Outline { depth, entries } => self.outline(*depth, entries),
                Node::Page(page) => {
                    if let Some(previous) = self.page.replace(page.page) {
                        self.finish_paragraph();
                        self.doc.start_element("w:p");
                        self.doc.start_element("w:pPr");
                        previous.write(&mut self.doc);
                        self.doc.end_element();
                        self.doc.end_element();
                    }
                }
                Node::Equation(body) => {
                    self.paragraph(None, depth, number);
                    crate::math::write(&mut self.doc, body);
                }
                Node::Textbox(textbox) => {
                    self.paragraph(None, depth, number);
                    self.drawings += 1;
                    self.doc.start_element("w:r");
                    textbox.write(&mut self.doc, self.drawings);
                    self.doc.end_element();
                }
                Node::Image(image) => {
                    self.paragraph(None, depth, number);
                    self.images.push(image.clone());
                    let id = self.images.len();
                    relationship(
                        &mut self.rels,
                        &format!("image{id}"),
                        "image",
                        &format!("media/image{id}.{}", image.extension),
                    );
                    if let Some(link) = link {
                        link.start(&mut self.doc);
                    }
                    self.doc.start_element("w:r");
                    self.drawings += 1;
                    image.write(&mut self.doc, self.drawings, id);
                    self.doc.end_element();
                    if link.is_some() {
                        self.doc.end_element();
                    }
                }
                Node::Paragraph { heading, body, style, layout } => {
                    self.finish_paragraph();
                    if let (Some(level), Some(Node::HeadingNumber { dest, .. })) =
                        (heading, body.first())
                        && self.headings.contains(*dest)
                    {
                        // Word's REF switch reads numbering from the bookmarked
                        // paragraph, so the bookmark must live inside it.
                        self.paragraph(*heading, *level, &mut Some(headings::NUM_ID));
                        let id = self.bookmark_start(*dest);
                        self.emit(&body[1..], depth, number, link);
                        self.bookmark_end(id);
                    } else {
                        self.styled_paragraph(
                            *heading,
                            depth,
                            number,
                            *style,
                            layout.unwrap_or_default(),
                        );
                        self.emit(body, depth, number, link);
                    }
                    self.finish_paragraph();
                }
                Node::Table { layout, rows, headers } => {
                    if number.is_some() {
                        self.paragraph(None, depth, number);
                    }
                    self.finish_paragraph();
                    self.table(layout, rows, *headers, link);
                }
                Node::List { ordered, items } => {
                    if number.is_some() {
                        self.paragraph(None, depth, number);
                    }
                    self.finish_paragraph();
                    self.lists.push(*ordered);
                    let id = self.lists.len() + 1;
                    for item in items {
                        let mut first = Some(id);
                        self.emit(item, depth + 1, &mut first, link);
                        if first.is_some() {
                            self.paragraph(None, depth + 1, &mut first);
                        }
                        self.finish_paragraph();
                    }
                }
                Node::Link { url, body } => {
                    self.links += 1;
                    let id = format!("link{}", self.links);
                    relationship(&mut self.rels, &id, "hyperlink", url);
                    self.emit(body, depth, number, Some(Hyperlink::External(&id)));
                }
                Node::InternalLink { dest, body } => {
                    let id = self.bookmark(*dest);
                    self.emit(body, depth, number, Some(Hyperlink::Internal(id)));
                }
                Node::CaptionNumber { dest, table, value, style } => {
                    self.paragraph(None, depth, number);
                    self.caption_number(*dest, *table, *value, style);
                }
                Node::HeadingNumber { text, .. } => {
                    self.paragraph(None, depth, number);
                    run(&mut self.doc, &format!("{text} "), &RunStyle::default(), false);
                }
                Node::Reference { dest, page, text, style }
                    if *page
                        || self.headings.can_reference(*dest, text)
                        || self.captions.contains(*dest) =>
                {
                    self.paragraph(None, depth, number);
                    self.reference(*dest, *page, text, style);
                }
                Node::Reference { text, style, .. } | Node::Text(text, style, _) => {
                    self.paragraph(None, depth, number);
                    if let Some(link) = link {
                        link.start(&mut self.doc);
                    }
                    run(&mut self.doc, text, style, link.is_some());
                    if link.is_some() {
                        self.doc.end_element();
                    }
                }
                Node::Footnote { label, .. } => {
                    self.paragraph(None, depth, number);
                    self.note_marker(label.is_some());
                }
                Node::NoteRef { target, .. } => {
                    self.paragraph(None, depth, number);
                    self.note_reference(*target);
                }
                Node::Linebreak | Node::Pagebreak | Node::Colbreak => {
                    self.paragraph(None, depth, number);
                    self.doc.start_element("w:r");
                    self.doc.start_element("w:br");
                    if matches!(node, Node::Pagebreak) {
                        self.doc.write_attribute("w:type", "page");
                    } else if matches!(node, Node::Colbreak) {
                        self.doc.write_attribute("w:type", "column");
                    }
                    self.doc.end_element();
                    self.doc.end_element();
                }
            }
        }
    }

    /// Cache linked labels inside a complex field. Page numbers are left
    /// to Word when it updates the TOC, as they depend on pagination.
    fn outline(&mut self, depth: Option<usize>, entries: &[OutlineEntry]) {
        self.finish_paragraph();
        if let Some(depth) = depth {
            self.paragraph(None, 0, &mut None);
            field_char(&mut self.doc, "begin");
            self.doc.start_element("w:r");
            self.doc.start_element("w:instrText");
            self.doc.write_attribute("xml:space", "preserve");
            self.doc.write_text(&format!(r#" TOC \o "1-{depth}" \h \z "#));
            self.doc.end_element();
            self.doc.end_element();
            field_char(&mut self.doc, "separate");
        }
        for (i, entry) in entries.iter().enumerate() {
            if i > 0 {
                self.finish_paragraph();
            }
            self.paragraph(None, entry.level.saturating_sub(1), &mut None);
            Hyperlink::Internal(self.bookmark(entry.dest)).start(&mut self.doc);
            run(&mut self.doc, &entry.text, &RunStyle::default(), false);
            self.doc.end_element();
        }
        if depth.is_some() {
            field_char(&mut self.doc, "end");
        }
        self.finish_paragraph();
    }

    fn table(
        &mut self,
        layout: &crate::table::TableLayout,
        rows: &[Vec<Cell>],
        headers: usize,
        link: Option<Hyperlink<'_>>,
    ) {
        if rows.is_empty() {
            return;
        }

        let w = &mut self.doc;
        w.start_element("w:tbl");
        layout.write(w);
        let outer_keep = self.keep_row_with_next;
        for (index, row) in rows.iter().enumerate() {
            self.doc.start_element("w:tr");
            layout.rows[index].write(&mut self.doc, index < headers);
            self.keep_row_with_next = outer_keep || layout.rows[index].keep_next;
            for cell in row {
                let w = &mut self.doc;
                w.start_element("w:tc");
                w.start_element("w:tcPr");
                cell.style.write_width(w);
                if cell.colspan > 1 {
                    val(w, "w:gridSpan", cell.colspan);
                }
                if let Some(start) = cell.merge {
                    val(w, "w:vMerge", if start { "restart" } else { "continue" });
                }
                cell.style.write_style(w);
                w.end_element();
                let previous = self.cell_alignment.replace(cell.style.horizontal);
                self.blocks(&cell.body, link);
                self.cell_alignment = previous;
                self.doc.end_element();
            }
            self.doc.end_element();
        }
        self.doc.end_element();
        self.keep_row_with_next = outer_keep;
        self.needs_paragraph = true;
    }

    fn paragraph(
        &mut self,
        heading: Option<usize>,
        depth: usize,
        number: &mut Option<usize>,
    ) {
        self.styled_paragraph(
            heading,
            depth,
            number,
            None,
            crate::paragraph::ParagraphLayout::default(),
        );
    }

    fn styled_paragraph(
        &mut self,
        heading: Option<usize>,
        depth: usize,
        number: &mut Option<usize>,
        style: Option<usize>,
        layout: crate::paragraph::ParagraphLayout,
    ) {
        if self.paragraph {
            return;
        }
        self.paragraph = true;
        self.needs_paragraph = false;
        let w = &mut self.doc;
        w.start_element("w:p");
        w.start_element("w:pPr");
        if let Some(index) = style {
            val(w, "w:pStyle", escape(&self.style_ids[index]));
        } else if let Some(level) = heading {
            val(w, "w:pStyle", format_args!("Heading{}", level.clamp(1, 9)));
        } else {
            val(
                w,
                "w:pStyle",
                if self.notes.writing { "FootnoteText" } else { "Normal" },
            );
        }
        // Pagination properties precede numbering in WordprocessingML. A
        // merged row must stay with its continuation even if the paragraph
        // explicitly disables keep-next. Emit each property at most once.
        let keep_next = self.keep_row_with_next.then_some(true).or(layout.keep_next);
        for (name, setting) in [
            ("w:keepNext", keep_next),
            ("w:keepLines", layout.keep_lines),
            ("w:pageBreakBefore", layout.page_break_before),
            ("w:widowControl", layout.widow_control),
        ] {
            match setting {
                Some(true) => empty(w, name),
                Some(false) => val(w, name, 0),
                None => {}
            }
        }
        let numbered = number.is_some();
        if let Some(id) = number.take() {
            w.start_element("w:numPr");
            val(w, "w:ilvl", depth.saturating_sub(1).min(8));
            val(w, "w:numId", id);
            w.end_element();
        }
        layout.write(w, depth > 0 || numbered);
        if !numbered && depth > 0 {
            // Continuation paragraphs line up with the first item's text.
            w.start_element("w:ind");
            w.write_attribute("w:left", &(depth.min(9) * 720));
            w.end_element();
        }
        if let Some(alignment) = self.cell_alignment.or(layout.alignment) {
            val(w, "w:jc", alignment);
        }
        w.end_element();
        if std::mem::take(&mut self.notes.pending) {
            notes::marker(w, None);
            run(w, " ", &RunStyle::default(), false);
        }
    }

    fn finish_paragraph(&mut self) {
        if self.paragraph {
            self.doc.end_element();
            self.paragraph = false;
        }
    }
}

fn run(w: &mut XmlWriter, text: &str, style: &RunStyle, link: bool) {
    w.start_element("w:r");
    w.start_element("w:rPr");
    if let Some(font) = style.font.as_deref().or(style.code.then_some("Consolas")) {
        let font = escape(font);
        w.start_element("w:rFonts");
        for name in ["w:ascii", "w:hAnsi", "w:cs"] {
            w.write_attribute(name, &font);
        }
        let east = style.east_asian_font.as_deref().map(escape);
        w.write_attribute("w:eastAsia", east.as_ref().unwrap_or(&font));
        w.end_element();
    }
    if style.bold {
        empty(w, "w:b");
        empty(w, "w:bCs");
    }
    if style.italic {
        empty(w, "w:i");
        empty(w, "w:iCs");
    }
    if style.strike {
        empty(w, "w:strike");
    }
    if let Some(color) = style.color.as_deref().or(link.then_some("0563C1")) {
        val(w, "w:color", color);
    }
    if let Some(tracking) = style.tracking_twips {
        val(w, "w:spacing", tracking);
    }
    if let Some(size) = style.size_pt {
        // Word stores font sizes in half points.
        let size = (size * 2.).round().clamp(1., 1638.) as u16;
        val(w, "w:sz", size);
        val(w, "w:szCs", size);
    }
    if style.underline || link {
        val(w, "w:u", "single");
    }
    w.end_element();

    for segment in text.split_inclusive(['\n', '\t']) {
        let s = segment.trim_end_matches(['\n', '\t', '\r']);
        if !s.is_empty() {
            w.start_element("w:t");
            w.write_attribute("xml:space", "preserve");
            w.write_text(&escape(s));
            w.end_element();
        }
        if segment.ends_with('\t') {
            empty(w, "w:tab");
        } else if segment.ends_with('\n') {
            empty(w, "w:br");
        }
    }
    w.end_element();
}
