//! Word-specific inputs for editable document export.

use crate::foundations::{Content, Module, Scope, Str, elem};
use crate::loading::DataSource;

/// Word template and named paragraph style directives.
pub(super) fn module() -> Module {
    let mut scope = Scope::deduplicating();
    scope.define_elem::<TemplateElem>();
    scope.define_elem::<StyleElem>();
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
