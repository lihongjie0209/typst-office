//! Word-specific inputs for editable document export.

use crate::foundations::{
    Cast, Content, Module, Scope, ShowFn, Smart, Str, Target, TargetElem, elem,
};
use crate::layout::{Abs, Length};
use crate::loading::DataSource;

/// Word template and named paragraph style directives.
pub(super) fn module() -> Module {
    let mut scope = Scope::deduplicating();
    scope.define_elem::<TemplateElem>();
    scope.define_elem::<SectionElem>();
    scope.define_elem::<StyleElem>();
    scope.define_elem::<DocxParElem>();
    scope.define_elem::<DocxFloatElem>();
    scope.define_elem::<DocxTextboxElem>();
    Module::new("docx", scope)
}

/// Import styles from a DOCX file. Use once at the document root.
/// Other output targets ignore this directive.
#[elem(since = "unreleased")]
pub struct TemplateElem {
    /// A project-relative path or raw DOCX bytes.
    #[required]
    pub source: DataSource,
}

/// Start a Word section at the next top-level content. Other formats ignore
/// this directive. Regular headers, footers, and numbering come from @page.
/// Use `auto` to inherit the regular content or `none` to leave a slot empty.
/// Each call resets all overrides. No page break is needed before it.
/// Use `#docx.section(page-start: 1, page-format: "lower-roman")` to
/// restart numbering in Roman numerals.
#[elem(since = "unreleased")]
pub struct SectionElem {
    /// Header for the first page of this section.
    pub first_header: Smart<Option<Content>>,
    /// Footer for the first page of this section.
    pub first_footer: Smart<Option<Content>>,
    /// Header for even pages in this section.
    pub even_header: Smart<Option<Content>>,
    /// Footer for even pages in this section.
    pub even_footer: Smart<Option<Content>>,
    /// Where to begin this section. By default Word starts a new page.
    pub start: Option<SectionStart>,
    /// Restart the page counter at this value (0 to 32767). Omit to continue.
    pub page_start: Option<usize>,
    /// Override the current page number format. To display a page number,
    /// also configure `page(numbering: "1")`.
    pub page_format: Option<PageNumberFormat>,
}

/// Where Word begins a section.
#[derive(Debug, Copy, Clone, Eq, PartialEq, Hash, Cast)]
pub enum SectionStart {
    /// Start on the next page.
    NextPage,
    /// Start on the next odd page.
    OddPage,
    /// Start on the next even page.
    EvenPage,
    /// Continue on the same page if the page layout permits.
    Continuous,
}

/// Native Word page number formats.
#[derive(Debug, Copy, Clone, Eq, PartialEq, Hash, Cast)]
pub enum PageNumberFormat {
    /// Decimal numbers (1, 2, 3).
    Decimal,
    /// Lowercase Roman numerals (i, ii, iii).
    LowerRoman,
    /// Uppercase Roman numerals (I, II, III).
    UpperRoman,
    /// Lowercase letters (a, b, c).
    LowerLetter,
    /// Uppercase letters (A, B, C).
    UpperLetter,
}

/// Apply a Word paragraph style to one or more paragraphs.
/// Other output targets retain the body.
#[elem(since = "unreleased")]
pub struct StyleElem {
    /// The style ID or the display name stored in the Word template.
    #[required]
    pub id: Str,
    /// The paragraphs to style.
    #[required]
    pub body: Content,
}

/// Anchor a picture to its paragraph in Word. Other targets retain the body
/// without floating it. The picture can be repositioned after export.
///
/// For example, `#docx.float(x: 20pt, y: 10pt)[#image("logo.png")]`
/// puts the picture 20 points to the right of the left margin and 10 points
/// below the top of the paragraph.
#[elem(name = "float", title = "Word Floating Image", since = "unreleased")]
pub struct DocxFloatElem {
    /// Horizontal offset from the left margin. Positive values move right.
    #[default]
    pub x: Length,
    /// Vertical offset from the paragraph. Positive values move down.
    #[default]
    pub y: Length,
    /// How surrounding text flows around the picture.
    #[default(FloatWrap::Square)]
    pub wrap: FloatWrap,
    /// A single image.
    #[required]
    pub body: Content,
}

/// Anchor an editable, fixed-size text box to the paragraph in Word.
/// Other targets retain the body in the normal flow. Allow enough height for
/// the text because Word can clip content that exceeds the box.
///
/// For example, `#docx.textbox(width: 160pt, height: 45pt)[*Important*]`
/// creates a movable box with bold text.
#[elem(name = "textbox", title = "Word Text Box", since = "unreleased")]
pub struct DocxTextboxElem {
    /// Width of the box.
    #[default(Abs::pt(160.0).into())]
    pub width: Length,
    /// Height of the box.
    #[default(Abs::pt(45.0).into())]
    pub height: Length,
    /// Horizontal offset from the left margin. Positive values move right.
    #[default]
    pub x: Length,
    /// Vertical offset from the paragraph. Positive values move down.
    #[default]
    pub y: Length,
    /// How surrounding text flows around the box.
    #[default(FloatWrap::Square)]
    pub wrap: FloatWrap,
    /// Formatted inline text and explicit line breaks.
    #[required]
    pub body: Content,
}

/// How text flows around a floating object in Word.
#[derive(Debug, Copy, Clone, Eq, PartialEq, Hash, Cast)]
pub enum FloatWrap {
    /// Flow on both sides of the object's bounding rectangle.
    Square,
    /// Put the object in front of text without wrapping.
    None,
    /// Allow text above and below the object only.
    TopBottom,
    /// Put the object behind text without wrapping.
    Behind,
}

/// Set Word paragraph spacing and pagination. Other targets retain the body.
///
/// Omitted properties inherit the current settings. For example,
/// `#docx.par(line: 28pt, before: 4pt, after: 6pt)[Text]` uses an exact
/// line height and independent paragraph gaps. An exact line height can
/// clip tall equations or inline pictures in Word.
///
/// Use `false` to turn off a pagination setting inherited from a Word style.
/// Rows in a vertical cell merge stay together even with `keep-next: false`.
#[elem(name = "par", title = "Word Paragraph", since = "unreleased")]
pub struct DocxParElem {
    /// Exact line height, overriding paragraph leading.
    pub line: Option<Length>,
    /// Space above each paragraph, overriding paragraph spacing.
    pub before: Option<Length>,
    /// Space below each paragraph, overriding paragraph spacing.
    pub after: Option<Length>,
    /// Keep the paragraph with the following paragraph on the same page.
    pub keep_next: Option<bool>,
    /// Keep all lines of the paragraph together on one page when possible.
    pub keep_lines: Option<bool>,
    /// Start the paragraph on a new page.
    pub page_break_before: Option<bool>,
    /// Prevent an isolated first or last line on a page.
    pub widow_control: Option<bool>,
    /// Paragraphs to format.
    #[required]
    pub body: Content,
}

/// Keep normal paragraph grouping, show rules and style inheritance.
pub(crate) const PAR_RULE: ShowFn<DocxParElem> = |elem, _, styles| {
    let body = elem.body.clone();
    if styles.get(TargetElem::target) != Target::Docx {
        return Ok(body);
    }
    Ok(body
        .set(DocxParElem::line, elem.line.get(styles))
        .set(DocxParElem::before, elem.before.get(styles))
        .set(DocxParElem::after, elem.after.get(styles))
        .set(DocxParElem::keep_next, elem.keep_next.get(styles))
        .set(DocxParElem::keep_lines, elem.keep_lines.get(styles))
        .set(DocxParElem::page_break_before, elem.page_break_before.get(styles))
        .set(DocxParElem::widow_control, elem.widow_control.get(styles)))
};
