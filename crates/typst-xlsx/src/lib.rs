//! Export a dedicated Typst workbook as an editable Excel spreadsheet.

mod encode;
mod formula;

use typst_library::diag::{At, SourceResult, bail};
use typst_library::engine::Engine;
use typst_library::excel::WorkbookElem;
use typst_library::format::DocumentFormatOptions;
use typst_library::foundations::{Array, Content, Output, StyleChain, Target};
use typst_library::introspection::{EmptyIntrospector, Introspector, Locator, TagElem};
use typst_library::model::{DocumentInfo, ParbreakElem};
use typst_library::routines::{Arenas, RealizationKind};
use typst_library::text::SpaceElem;
use typst_syntax::Span;

/// A typed workbook, independent of page layout and the Excel writer.
pub struct XlsxDocument {
    sheets: Array,
    span: Span,
}

impl XlsxDocument {
    /// The evaluated worksheets in workbook order.
    pub fn sheets(&self) -> &Array {
        &self.sheets
    }

    /// The source span of the workbook element.
    pub fn span(&self) -> Span {
        self.span
    }
}

impl Output for XlsxDocument {
    fn target() -> Target {
        Target::Xlsx
    }

    fn create(
        engine: &mut Engine,
        content: &Content,
        styles: StyleChain,
    ) -> SourceResult<Self> {
        let mut info = DocumentInfo::default();
        let mut options = DocumentFormatOptions::new(&engine.library.formats);
        let arenas = Arenas::default();
        let children = (engine.library.routines.realize)(
            RealizationKind::Document { info: &mut info, options: &mut options },
            engine,
            &mut Locator::root().split(),
            &arenas,
            content,
            styles,
        )?;
        let mut workbook = None;
        for (child, _) in children {
            if child.is::<TagElem>()
                || child.is::<SpaceElem>()
                || child.is::<ParbreakElem>()
            {
                continue;
            }
            let Some(elem) = child.to_packed::<WorkbookElem>() else {
                bail!(
                    child.span(),
                    "expected an excel.workbook, found {}",
                    child.elem().name()
                );
            };
            if workbook.is_some() {
                bail!(child.span(), "only one excel.workbook is allowed per XLSX file");
            }
            workbook = Some(Self { sheets: elem.sheets.clone(), span: child.span() });
        }
        let Some(workbook) = workbook else {
            bail!(content.span(), "expected one excel.workbook for XLSX export");
        };
        Ok(workbook)
    }

    fn introspector(&self) -> &dyn Introspector {
        &EmptyIntrospector
    }
}

/// Validate the workbook and return an XLSX package. No file is opened until
/// the entire workbook has been encoded successfully.
pub fn xlsx(document: &XlsxDocument) -> SourceResult<Vec<u8>> {
    encode::encode(&document.sheets).at(document.span)
}
