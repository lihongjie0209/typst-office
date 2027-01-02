//! Match explicit worksheet arguments to evaluated cells. Only the workbook
//! retains a span. Avoid guessing the source of generated rows, native tables
//! or arguments following a spread.

use serde_json::{Value as Json, json};
use typst::World;
use typst::foundations::{Dict, Value};
use typst::syntax::ast::{Arg, Args, ArrayItem, AstNode, Expr};
use typst::syntax::{Source, VirtualRoot};
use typst_xlsx::XlsxDocument;

const LIMIT: usize = 4096;
const COLUMNS: usize = 16384;

pub(crate) fn locations(world: &dyn World, document: &XlsxDocument) -> Json {
    let Some(id) = document
        .span()
        .id()
        .filter(|id| matches!(id.root(), VirtualRoot::Project))
    else {
        return json!([]);
    };
    let Ok(source) = world.source(id) else { return json!([]) };
    let Some(workbook) = source
        .find(document.span())
        .and_then(|node| node.get().cast::<Expr>())
    else {
        return json!([]);
    };
    Json::Array(map(&source, workbook, document.sheets().as_slice()))
}

fn call<'a>(expr: Expr<'a>, name: &str) -> Option<Args<'a>> {
    let Expr::FuncCall(func) = expr else { return None };
    let Expr::FieldAccess(field) = func.callee() else { return None };
    let Expr::Ident(module) = field.target() else { return None };
    (module.as_str() == "excel" && field.field().as_str() == name).then(|| func.args())
}

fn positional(args: Args<'_>) -> impl Iterator<Item = Expr<'_>> {
    args.items()
        .take_while(|arg| !matches!(arg, Arg::Spread(_)))
        .filter_map(|arg| if let Arg::Pos(expr) = arg { Some(expr) } else { None })
}

fn elements(array: typst::syntax::ast::Array<'_>) -> impl Iterator<Item = Expr<'_>> {
    array
        .items()
        .map_while(|item| if let ArrayItem::Pos(expr) = item { Some(expr) } else { None })
        .fuse()
}

fn map(source: &Source, workbook: Expr<'_>, sheets: &[Value]) -> Vec<Json> {
    let mut points = vec![];
    let Some(args) = call(workbook, "workbook") else { return points };
    let id = source.id();
    let file = id.vpath().get_without_slash();
    if file.is_empty() || file.len() > 1024 || file.starts_with('<') {
        return points;
    }
    for (index, (expr, sheet)) in positional(args).zip(sheets).enumerate() {
        if points.len() >= LIMIT {
            break;
        }
        let (Some(args), Value::Dict(props)) = (call(expr, "sheet"), sheet) else {
            continue;
        };
        let mut rows = positional(args);
        let Some(name) = rows.next() else { continue };
        if let Expr::Str(s) = name
            && !matches!(props.get("name"), Ok(Value::Str(n)) if n.as_str() == s.get().as_str())
        {
            continue;
        }
        let mut add = |expr: Expr<'_>, row: usize, col: usize| {
            if points.len() < LIMIT
                && let Some(node) = source.find(expr.span())
                && let Some((line, column)) =
                    source.lines().byte_to_line_column(node.offset())
            {
                let mut point = json!({
                    "file": file, "line": line + 1, "column": column + 1,
                    "sheet": index + 1, "row": row, "col": col,
                });
                // Match the full argument, even when a formula is wrapped
                // across lines. A single scalar already has exact coverage.
                if let Some((end_line, end_column)) =
                    source.lines().byte_to_line_column(node.range().end)
                    && (end_line != line || end_column > column + 1)
                {
                    point["endLine"] = json!(end_line + 1);
                    point["endColumn"] = json!(end_column + 1);
                }
                points.push(point);
            }
            points.len() < LIMIT
        };
        if let Ok(Value::Array(values)) = props.get("rows") {
            map_rows(rows, values.as_slice(), &mut add);
        }
        if let Ok(Value::Array(cells)) = props.get("cells")
            && let Some(array) = args.items().find_map(|arg| match arg {
                Arg::Named(pair) if pair.name().as_str() == "cells" => Some(pair.expr()),
                _ => None,
            })
            && let Expr::Array(array) = array
        {
            for (item, cell) in elements(array).zip(cells.iter()) {
                if call(item, "at").is_some()
                    && let Value::Dict(spec) = cell
                    && let Ok(Value::Str(at)) = spec.get("at")
                    && let Some((row, col)) = address(at.as_str())
                    && !add(item, row, col)
                {
                    break;
                }
            }
        }
    }
    points
}

fn map_rows<'a>(
    rows: impl Iterator<Item = Expr<'a>>,
    values: &[Value],
    add: &mut impl FnMut(Expr<'a>, usize, usize) -> bool,
) {
    // Mirror write_sheet's occupancy rule even for dynamically supplied rows.
    let mut free = vec![0; COLUMNS];
    for (i, (expr, cells)) in rows.zip(values).enumerate() {
        let Value::Array(cells) = cells else { return };
        let mut args = call(expr, "row").into_iter().flat_map(positional);
        let mut tuple = match expr {
            Expr::Array(array) => Some(elements(array)),
            _ => None,
        };
        let mut col = 0;
        for cell in cells {
            while col < COLUMNS && free[col] > i {
                col += 1;
            }
            let Value::Dict(props) = cell else { return };
            let width = extent(props, "colspan");
            if width > COLUMNS - col {
                return;
            }
            free[col..col + width].fill(i.saturating_add(extent(props, "rowspan")));
            if let Some(arg) = args.next().or_else(|| tuple.as_mut()?.next())
                && !add(arg, i + 1, col + 1)
            {
                return;
            }
            col += width;
        }
    }
}

fn extent(props: &Dict, key: &str) -> usize {
    match props.get(key) {
        Ok(Value::Int(n)) => usize::try_from(*n).unwrap_or(1).max(1),
        _ => 1,
    }
}

fn address(at: &str) -> Option<(usize, usize)> {
    let at = at.strip_prefix('$').unwrap_or(at);
    let (letters, digits) =
        at.split_at(at.bytes().take_while(u8::is_ascii_alphabetic).count());
    if !(1..=3).contains(&letters.len()) {
        return None;
    }
    let col = letters
        .bytes()
        .fold(0usize, |v, c| v * 26 + usize::from(c.to_ascii_uppercase() - b'A' + 1));
    let row = digits.strip_prefix('$').unwrap_or(digits).parse().ok()?;
    (col <= COLUMNS && (1..=1_048_576).contains(&row)).then_some((row, col))
}

#[cfg(test)]
mod tests {
    use typst::foundations::{array, dict};
    use typst::syntax::{FileId, RootedPath, VirtualPath};

    use super::*;

    #[test]
    fn multiline_formula_covers_the_whole_argument() {
        let source = Source::new(
            RootedPath::new(VirtualRoot::Project, VirtualPath::new("book.typ").unwrap())
                .intern(),
            r#"#excel.workbook(excel.sheet("Orders",excel.row(excel.formula(
  "SUM(A1:A4)"
))))"#,
        );
        let book = source.root().children().find_map(|node| node.cast::<Expr>()).unwrap();
        let sheets = array![dict! {
            "name" => "Orders",
            "rows" => array![array![dict! {"value" => 1}]],
        }];
        let points = map(&source, book, sheets.as_slice());
        assert_eq!(points[0]["line"], 1);
        assert_eq!(points[0]["endLine"], 3);
        assert_eq!(points[0]["endColumn"], 2);
    }

    #[test]
    fn merged_and_fixed_cells() {
        let source = Source::new(
            FileId::new(RootedPath::new(
                VirtualRoot::Project,
                VirtualPath::new("book.typ").unwrap(),
            )),
            r#"#excel.workbook(
excel.sheet("表",
excel.row(excel.cell("中", colspan: 2, rowspan: 2), "🚀"),
excel.row("字", 2),
cells: (excel.at("$AA$4", 5),)),
excel.sheet("Two", excel.row(1, ..items, 3)))"#,
        );
        let book = source.root().children().find_map(|node| node.cast::<Expr>()).unwrap();
        let cell = dict! { "value" => 1 };
        let sheets = array![
            dict! {
                "name" => "表",
                "rows" => array![
                    array![dict! { "colspan" => 2, "rowspan" => 2 }, cell.clone()],
                    array![cell.clone(), cell.clone()],
                ],
                "cells" => array![dict! { "at" => "$AA$4" }],
            },
            dict! {
                "name" => "Two",
                "rows" => array![array![cell.clone(), cell.clone(), cell]],
            },
        ];
        let points = map(&source, book, sheets.as_slice());
        assert_eq!(points.len(), 6);
        assert_eq!(points[1]["col"], 3);
        assert_eq!(points[2]["col"], 3);
        assert_eq!(
            points[3],
            json!({
                "file":"book.typ", "line":4, "column":16, "sheet":1, "row":2, "col":4
            })
        );
        assert_eq!(points[4]["row"], 4);
        assert_eq!(points[4]["col"], 27);
        assert_eq!(points[5]["sheet"], 2);
    }
}
