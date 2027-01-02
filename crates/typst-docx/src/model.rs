use typst_library::foundations::Label;
use typst_library::introspection::{Location, Tag};
use typst_syntax::Span;

/// UTF-8 byte ranges in a merged Word run and their original source spans.
pub(crate) type TextSpans = Vec<(std::ops::Range<usize>, Span)>;

#[derive(Debug, Clone)]
pub(crate) enum Node {
    Tag(Tag),
    Page(Box<crate::encode::running::Section>),
    Image(crate::image::Image),
    Textbox(crate::encode::textbox::Textbox),
    Equation(typst_library::foundations::Content),
    Table {
        headers: usize,
        layout: crate::table::TableLayout,
        rows: Vec<Vec<Cell>>,
    },
    Paragraph {
        heading: Option<usize>,
        layout: Option<crate::paragraph::ParagraphLayout>,
        style: Option<usize>,
        body: Vec<Node>,
    },
    Text(String, RunStyle, TextSpans),
    CaptionNumber {
        dest: Location,
        table: bool,
        value: i32,
        style: RunStyle,
    },
    HeadingNumber {
        dest: Location,
        pattern: typst_library::model::NumberingPattern,
        text: String,
    },
    Reference {
        dest: Location,
        page: bool,
        text: String,
        style: RunStyle,
    },
    Footnote {
        label: Option<Label>,
        body: Vec<Node>,
    },
    NoteRef {
        target: Label,
        span: Span,
    },
    Linebreak,
    Pagebreak,
    Colbreak,
    List {
        ordered: bool,
        items: Vec<Vec<Node>>,
    },
    Link {
        url: String,
        body: Vec<Node>,
    },
    InternalLink {
        dest: Location,
        body: Vec<Node>,
    },
    Outline {
        depth: Option<usize>,
        entries: Vec<OutlineEntry>,
    },
}

#[derive(Debug, Clone)]
pub(crate) struct OutlineEntry {
    pub dest: Location,
    pub level: usize,
    pub text: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct RunStyle {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub code: bool,
    pub size_pt: Option<f64>,
    pub font: Option<String>,
    pub east_asian_font: Option<String>,
    pub tracking_twips: Option<i16>,
    pub color: Option<String>,
}

#[derive(Debug, Clone)]
pub(crate) struct Cell {
    pub style: crate::table::CellStyle,
    pub body: Vec<Node>,
    pub colspan: usize,
    /// Restart or continue a vertical merge, if any.
    pub merge: Option<bool>,
}
