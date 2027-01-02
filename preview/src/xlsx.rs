//! Conservative, all-or-nothing input patches for Typst workbooks.

// Keep the accepted expression grammar in sync with the exporter.
#[path = "../../crates/typst-xlsx/src/formula.rs"]
mod formula;

use std::collections::{BTreeMap, HashSet};
use std::io::{Cursor, Read};

use roxmltree::{Document, Node, ParsingOptions};
use serde_json::{Value, json};
use zip::ZipArchive;

const MAX_BYTES: usize = 8 << 20;
const MAX_CHANGES: usize = 256;
const STRINGS: &str = "xl/sharedStrings.xml";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
type Parts = BTreeMap<String, String>;

#[derive(Default)]
struct Patch {
    inputs: Vec<Value>,
    cache_changed: bool,
}

/// Return one-based cell updates in workbook order, or request a full reload.
/// Even an unchanged sheet can reference changed strings, so visit every sheet.
pub fn delta(old: &[u8], new: &[u8]) -> Option<Vec<Value>> {
    let mut old = unpack(old)?;
    let mut new = unpack(new)?;
    let before = strings(old.remove(STRINGS))?;
    let after = strings(new.remove(STRINGS))?;
    let (paths, sheets) = worksheets(&old)?;
    let mut patch = Patch::default();
    for (index, path) in paths.into_iter().enumerate() {
        diff_sheet(
            index + 1,
            &old.remove(&path)?,
            &new.remove(&path)?,
            &before,
            &after,
            &sheets,
            &mut patch,
        )?;
    }

    // Only ordinary static parts may remain. Charts, tables, pivots, images,
    // external references etc. can depend on even a single changed cell.
    if old != new
        || old.keys().any(|key| {
            !matches!(
                key.as_str(),
                "[Content_Types].xml"
                    | "_rels/.rels"
                    | "xl/_rels/workbook.xml.rels"
                    | "xl/workbook.xml"
                    | "xl/styles.xml"
                    | "xl/theme/theme1.xml"
                    | "docProps/app.xml"
            )
        })
    {
        return None;
    }
    // A cache-only change has no input that would trigger dependency updates.
    if patch.inputs.is_empty() && patch.cache_changed {
        return None;
    }
    Some(patch.inputs)
}

pub(crate) fn unpack(bytes: &[u8]) -> Option<Parts> {
    if bytes.len() > MAX_BYTES {
        return None;
    }
    let mut archive = ZipArchive::new(Cursor::new(bytes)).ok()?;
    if archive.len() > 64 {
        return None;
    }
    let mut remaining = MAX_BYTES;
    let mut parts = Parts::new();
    for index in 0..archive.len() {
        let file = archive.by_index(index).ok()?;
        let name = file.name().to_owned();
        if file.size() > remaining as u64 {
            return None;
        }
        let mut xml = String::new();
        let size = file.take(remaining as u64 + 1).read_to_string(&mut xml).ok()?;
        remaining = remaining.checked_sub(size)?;
        // Typst updates creation/modification timestamps on each export.
        if name != "docProps/core.xml" && parts.insert(name, xml).is_some() {
            return None;
        }
    }
    Some(parts)
}

pub(crate) fn parse(xml: &str) -> Option<Document<'_>> {
    let options = ParsingOptions { nodes_limit: 200_000, ..Default::default() };
    Document::parse_with_options(xml, options).ok()
}

pub(crate) fn worksheets(parts: &Parts) -> Option<(Vec<String>, HashSet<String>)> {
    let book = parse(parts.get("xl/workbook.xml")?)?;
    let rels = parse(parts.get("xl/_rels/workbook.xml.rels")?)?;
    let mut paths = vec![];
    let mut names = HashSet::new();
    if book.descendants().any(|n| {
        n.has_tag_name("calcPr")
            && (n.attribute("calcMode").is_some_and(|mode| mode != "auto")
                || n.attribute("iterate").is_some_and(|v| v != "0" && v != "false"))
    }) {
        return None;
    }
    for sheet in book.descendants().filter(|n| n.has_tag_name("sheet")) {
        if !names.insert(sheet.attribute("name")?.to_lowercase()) {
            return None;
        }
        let id = sheet.attribute((REL, "id"))?;
        let rel = rels
            .root_element()
            .children()
            .find(|n| n.attribute("Id") == Some(id))?;
        let target = rel.attribute("Target")?;
        if !rel.attribute("Type")?.ends_with("/worksheet")
            || !target.starts_with("worksheets/sheet")
            || !target.ends_with(".xml")
            || target.contains("..")
            || paths.len() >= parts.len()
        {
            return None;
        }
        paths.push(format!("xl/{target}"));
    }
    (!paths.is_empty()).then_some((paths, names))
}

fn strings(xml: Option<String>) -> Option<Vec<String>> {
    let Some(xml) = xml else { return Some(vec![]) };
    let doc = parse(&xml)?;
    let mut values = vec![];
    for item in doc.root_element().children().filter(Node::is_element) {
        let text = item.first_element_child()?;
        if !item.has_tag_name("si")
            || !text.has_tag_name("t")
            || text.next_sibling_element().is_some()
            || text.first_element_child().is_some()
            || text.children().count() > 1
        {
            return None; // No rich text.
        }
        let value = text.text().unwrap_or_default();
        if value.len() > 4096
            || value.contains("_x")
                && value.as_bytes().windows(7).any(|w| {
                    w.starts_with(b"_x")
                        && w[6] == b'_'
                        && w[2..6].iter().all(u8::is_ascii_hexdigit)
                })
        {
            return None; // OOXML control-character escapes require special decoding.
        }
        values.push(value.to_owned());
    }
    Some(values)
}

fn diff_sheet(
    sheet: usize,
    old: &str,
    new: &str,
    before: &[String],
    after: &[String],
    sheets: &HashSet<String>,
    patch: &mut Patch,
) -> Option<()> {
    let left = parse(old)?;
    let right = parse(new)?;
    if left.descendants().any(|n| {
        matches!(
            n.tag_name().name(),
            "conditionalFormatting" | "autoFilter" | "extLst" | "sheetProtection"
        )
    }) {
        return None;
    }

    // Only the text of an ordinary formula or a cell value may change.
    // Compare the rest verbatim, including cell coordinates, types, styles,
    // unpopulated cells and the worksheet structure.
    let mut a = 0;
    let mut b = 0;
    let mut prev = (0, 0);
    // An uncached Typst formula has an empty <v></v>. Leave such elements
    // in the verbatim comparison rather than expecting a child text node.
    let has_value =
        |n: &Node| n.has_tag_name("f") || (n.has_tag_name("v") && n.has_children());
    let mut values = right.descendants().filter(has_value);
    for v in left.descendants().filter(has_value) {
        let w = values.next()?;
        let cell = v.parent_element()?;
        let x = v.first_child()?.range();
        let y = w.first_child()?.range();
        if v.tag_name() != w.tag_name()
            || !cell.has_tag_name("c")
            || !v.first_child()?.is_text()
            || !w.first_child()?.is_text()
            || v.children().count() != 1
            || w.children().count() != 1
            || old.get(a..x.start)? != new.get(b..y.start)?
        {
            return None;
        }
        a = x.end;
        b = y.end;
        let (row, col) = coordinate(cell.attribute("r")?)?;
        let parent = cell.parent_element()?;
        if !parent.has_tag_name("row")
            || parent.attribute("r")?.parse::<usize>().ok()? != row
        {
            return None;
        }
        let first = v.text()?;
        let second = w.text()?;
        if v.has_tag_name("v") && cell.first_element_child()?.has_tag_name("f") {
            // A formula cache is a result, never an edit. Assigning it would
            // silently replace the expression with a constant.
            if (row, col) != prev
                || v.prev_sibling_element()? != cell.first_element_child()?
            {
                return None;
            }
            patch.cache_changed |= first != second;
            continue;
        }
        if (row, col) <= prev || cell.first_element_child()? != v {
            return None;
        }
        prev = (row, col);
        if v.has_tag_name("f") {
            if v.attributes().next().is_some()
                || !matches!(cell.attribute("t").unwrap_or("n"), "n" | "str" | "b")
                || !valid_expression(first, sheets)
                || !valid_expression(second, sheets)
            {
                return None;
            }
            if first != second {
                if patch.inputs.len() >= MAX_CHANGES {
                    return None;
                }
                patch.inputs.push(json!({
                    "sheet":sheet, "row":row, "col":col,
                    "previousFormula":first, "formula":second,
                }));
            }
            continue;
        }
        let value = match cell.attribute("t").unwrap_or("n") {
            "s" => {
                let from = before.get(first.parse::<usize>().ok()?)?;
                let to = after.get(second.parse::<usize>().ok()?)?;
                if from == to {
                    continue;
                }
                if to.is_empty() {
                    return None;
                }
                Value::String(to.clone())
            }
            _ if first == second => continue,
            "n" => {
                let number = second.parse::<f64>().ok()?;
                if !number.is_finite() || !first.parse::<f64>().ok()?.is_finite() {
                    return None;
                }
                Value::from(number)
            }
            _ => return None,
        };
        if patch.inputs.len() >= MAX_CHANGES {
            return None;
        }
        patch
            .inputs
            .push(json!({"sheet":sheet,"row":row,"col":col,"value":value}));
    }
    (values.next().is_none() && old.get(a..)? == new.get(b..)?).then_some(())
}

fn valid_expression(expr: &str, sheets: &HashSet<String>) -> bool {
    let upper = expr.to_ascii_uppercase();
    !upper.contains("NOW(")
        && !upper.contains("TODAY(")
        && formula::validate(expr, sheets).is_ok_and(|canonical| canonical == expr)
}

pub(crate) fn coordinate(address: &str) -> Option<(usize, usize)> {
    let split = address.find(|c: char| c.is_ascii_digit())?;
    let (letters, digits) = address.split_at(split);
    if letters.len() > 3 || !letters.bytes().all(|b| b.is_ascii_uppercase()) {
        return None;
    }
    let col = letters.bytes().fold(0, |n, b| n * 26 + usize::from(b - b'A' + 1));
    let row = digits.parse().ok()?;
    ((1..=1_048_576).contains(&row) && (1..=16_384).contains(&col)).then_some((row, col))
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use zip::ZipWriter;
    use zip::write::SimpleFileOptions;

    use super::*;

    fn workbook(cells: &str, strings: &str, extra: Option<&str>) -> Vec<u8> {
        let mut zip = ZipWriter::new(Cursor::new(vec![]));
        let mut part = |path: &str, content: &str| {
            zip.start_file(path, SimpleFileOptions::default()).unwrap();
            zip.write_all(content.as_bytes()).unwrap();
        };
        part(
            "xl/workbook.xml",
            &format!(
                r#"<workbook xmlns:r="{REL}"><sheets><sheet name="A" r:id="rId1"/></sheets></workbook>"#
            ),
        );
        part(
            "xl/_rels/workbook.xml.rels",
            &format!(
                r#"<Relationships><Relationship Id="rId1" Type="{REL}/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#
            ),
        );
        part(
            "xl/worksheets/sheet1.xml",
            &format!(
                "<worksheet><sheetData><row r='2'>{cells}</row></sheetData></worksheet>"
            ),
        );
        if !strings.is_empty() {
            part(STRINGS, &format!("<sst>{strings}</sst>"));
        }
        if let Some(extra) = extra {
            part(extra, "<extra/>");
        }
        zip.finish().unwrap().into_inner()
    }

    #[test]
    fn shared_strings_are_compared_by_value_and_metadata_is_ignored() {
        let cells = "<c r='A2' t='s'><v>0</v></c><c r='AA2' t='s'><v>1</v></c>";
        let old = workbook(cells, "<si><t>Old</t></si><si><t>B</t></si>", None);
        let new = workbook(
            "<c r='A2' t='s'><v>1</v></c><c r='AA2' t='s'><v>0</v></c>",
            "<si><t>B</t></si><si><t>新 &amp; New</t></si>",
            Some("docProps/core.xml"),
        );
        assert_eq!(
            delta(&old, &new).unwrap(),
            vec![json!({"sheet":1, "row":2, "col":1, "value":"新 & New"})]
        );
        assert_eq!(delta(&old, &old), Some(vec![]));
        let changed = workbook(cells, "<si><t>A</t></si><si><t>B</t></si>", None);
        assert_eq!(delta(&old, &changed).unwrap()[0]["value"], "A");
    }

    #[test]
    fn only_plain_numeric_changes_are_patchable() {
        let cell = "<c r='AA2'><v>123</v></c>";
        let baseline = workbook(cell, "", None);
        let changed = workbook(&cell.replace("123", "-4.5"), "", None);
        assert_eq!(
            delta(&baseline, &changed).unwrap(),
            vec![json!({"sheet":1, "row":2, "col":27, "value":-4.5})]
        );
        for invalid in [
            cell.replace("123", "NaN"),
            cell.replace("AA2", "B2"),
            cell.replace(" r=", " s='1' r="),
            cell.replace("<v>", "<f>1</f><v>"),
            cell.replace(" r=", " t='s' r="),
            String::new(),
        ] {
            assert!(delta(&baseline, &workbook(&invalid, "", None)).is_none());
        }
        let formula = workbook(&cell.replace("<v>", "<f>123</f><v>"), "", None);
        assert_eq!(delta(&formula, &formula), Some(vec![]));
        let chart = workbook(cell, "", Some("xl/charts/chart1.xml"));
        assert!(delta(&chart, &chart).is_none());
        assert!(delta(&baseline, b"broken zip").is_none());
    }

    #[test]
    fn preserve_formula_chain_and_ignore_changed_cached_results() {
        let cells = "<c r='A2'><v>3</v></c><c r='B2'><f>A2*2</f><v>6</v></c>\
            <c r='C2' t='str'><f>SUM(A!A2:B2)</f><v></v></c>";
        let old = workbook(cells, "", None);
        let new = workbook(&cells.replace(">3<", ">4<").replace(">6<", ">8<"), "", None);
        assert_eq!(
            delta(&old, &new),
            Some(vec![json!({"sheet":1,"row":2,"col":1,"value":4.0})])
        );
        for unsafe_edit in [
            cells.replace("A2*2", "NOW()"),
            cells.replace("A2*2", "INDIRECT(A2)"),
            cells.replace("A2*2", "=A2"),
            cells.replace("A2*2", "Other!A2"),
            cells.replace("A2*2", "A2*2<!--hidden-->"),
            cells.replace(">6<", ">8<"),
            cells.replace("<f>", "<f t='shared'>"),
        ] {
            assert!(delta(&old, &workbook(&unsafe_edit, "", None)).is_none());
        }
    }

    #[test]
    fn patch_cached_and_uncached_formulas_in_order() {
        let cells = "<c r='A2'><v>3</v></c><c r='B2'><f>A2*2</f><v>6</v></c>\
            <c r='C2' t='str'><f>SUM(A!A2:B2)</f><v></v></c>";
        let next = cells
            .replace("A2*2", "A!A2+4")
            .replace(">6<", ">7<")
            .replace("SUM(A!A2:B2)", "IF(B2&gt;1,B2,0)");
        assert_eq!(
            delta(&workbook(cells, "", None), &workbook(&next, "", None)),
            Some(vec![
                json!({"sheet":1,"row":2,"col":2,"previousFormula":"A2*2","formula":"A!A2+4"}),
                json!({"sheet":1,"row":2,"col":3,"previousFormula":"SUM(A!A2:B2)","formula":"IF(B2>1,B2,0)"}),
            ])
        );
        for unsupported in [
            next.replace("r='B2'", "r='D2'"),
            next.replace("A!A2+4", "TODAY()"),
            next.replace("<f>", "<f t='array'>"),
            next.replace("A!A2+4", "1+"),
            next.replace("<f>A!A2+4</f>", ""),
        ] {
            assert!(
                delta(&workbook(cells, "", None), &workbook(&unsupported, "", None))
                    .is_none()
            );
        }
    }

    #[test]
    fn unsupported_formulas_require_reopen_even_if_unchanged() {
        for f in
            ["NOW()", "today()", "RAND()", "[External]A!A1", "Missing!A1", "INDIRECT(A2)"]
        {
            let cells = format!("<c r='A2'><v>3</v></c><c r='B2'><f>{f}</f><v>9</v></c>");
            let old = workbook(&cells, "", None);
            let new = workbook(&cells.replace(">3<", ">4<"), "", None);
            assert!(delta(&old, &new).is_none(), "{f}");
        }
    }

    #[test]
    fn respects_limits() {
        assert_eq!(coordinate("XFD1048576"), Some((1_048_576, 16_384)));
        assert_eq!(coordinate("XFE2"), None);
        assert_eq!(coordinate("A0"), None);
        let mut cells = String::from("<c r='A2'><v>1</v></c>");
        for r in 3..=MAX_CHANGES + 2 {
            cells.push_str(&format!("</row><row r='{r}'><c r='A{r}'><v>1</v></c>"));
        }
        assert!(
            delta(
                &workbook(&cells, "", None),
                &workbook(&cells.replace(">1<", ">2<"), "", None),
            )
            .is_none()
        );
        assert!(unpack(&workbook(&" ".repeat(MAX_BYTES), "", None)).is_none());
    }
}
