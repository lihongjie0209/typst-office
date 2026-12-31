//! Word-specific inputs for editable document export.

use crate::foundations::{
    Content, Module, Scope, ShowFn, Smart, Str, Target, TargetElem, elem,
};
use crate::layout::Length;
use crate::loading::DataSource;

/// Word template and named paragraph style directives.
pub(super) fn module() -> Module {
    let mut scope = Scope::deduplicating();
    scope.define_elem::<TemplateElem>();
    scope.define_elem::<SectionElem>();
    scope.define_elem::<StyleElem>();
    scope.define_elem::<DocxParElem>();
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
/// Each call resets all four overrides. No page break is needed before it.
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

/// Set Word paragraph spacing without changing the body on other targets.
///
/// Omitted properties inherit the current settings. For example,
/// `#docx.par(line: 28pt, before: 4pt, after: 6pt)[Text]` uses an exact
/// line height and independent paragraph gaps. An exact line height can
/// clip tall equations or inline pictures in Word.
#[elem(name = "par", title = "Word Paragraph", since = "unreleased")]
pub struct DocxParElem {
    /// Exact line height, overriding paragraph leading.
    pub line: Option<Length>,
    /// Space above each paragraph, overriding paragraph spacing.
    pub before: Option<Length>,
    /// Space below each paragraph, overriding paragraph spacing.
    pub after: Option<Length>,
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
        .set(DocxParElem::after, elem.after.get(styles)))
};
