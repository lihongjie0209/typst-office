//! Conservative, all-or-nothing patches for static Typst workbooks.
use std::collections::BTreeMap;
use std::io::{Cursor, Read};

use roxmltree::{Document, Node, ParsingOptions};
use serde_json::{Value, json};
use zip::ZipArchive;

const MAX_BYTES: usize = 8 << 20;
const MAX_CHANGES: usize = 256;
const STRINGS: &str = "xl/sharedStrings.xml";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
type Parts = BTreeMap<String, String>;

/// Return one-based cell updates in workbook order, or request a full reload.
/// Even an unchanged sheet can reference changed strings, so visit every sheet.
pub fn delta(old: &[u8], new: &[u8]) -> Option<Vec<Value>> {
    let mut old = unpack(old)?;
    let mut new = unpack(new)?;
    let before = strings(old.remove(STRINGS))?;
    let after = strings(new.remove(STRINGS))?;
    let paths = worksheets(&old)?;
    let mut changes = vec![];
    for (index, path) in paths.into_iter().enumerate() {
        diff_sheet(
            index + 1,
            &old.remove(&path)?,
            &new.remove(&path)?,
            &before,
            &after,
            &mut changes,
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
    Some(changes)
}

fn unpack(bytes: &[u8]) -> Option<Parts> {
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

fn parse(xml: &str) -> Option<Document<'_>> {
    let options = ParsingOptions { nodes_limit: 200_000, ..Default::default() };
    Document::parse_with_options(xml, options).ok()
}

fn worksheets(parts: &Parts) -> Option<Vec<String>> {
    let book = parse(parts.get("xl/workbook.xml")?)?;
    let rels = parse(parts.get("xl/_rels/workbook.xml.rels")?)?;
    let mut paths = vec![];
    for sheet in book.descendants().filter(|n| n.has_tag_name("sheet")) {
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
    (!paths.is_empty()).then_some(paths)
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
    changes: &mut Vec<Value>,
) -> Option<()> {
    let left = parse(old)?;
    let right = parse(new)?;
    if left.descendants().any(|n| {
        matches!(
            n.tag_name().name(),
            "f" | "conditionalFormatting" | "autoFilter" | "extLst" | "sheetProtection"
        )
    }) {
        return None;
    }

    // Compare all XML outside value text verbatim. This preserves references,
    // styles, types, row/column layout and even blank cells.
    let mut a = 0;
    let mut b = 0;
    let mut prev = (0, 0);
    let mut values = right.descendants().filter(|n| n.has_tag_name("v"));
    for v in left.descendants().filter(|n| n.has_tag_name("v")) {
        let w = values.next()?;
        let cell = v.parent_element()?;
        let x = v.first_child()?.range();
        let y = w.first_child()?.range();
        if !cell.has_tag_name("c")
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
            || (row, col) <= prev
        {
            return None;
        }
        prev = (row, col);

        let first = v.text()?;
        let second = w.text()?;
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
        if changes.len() >= MAX_CHANGES {
            return None;
        }
        changes.push(json!({"sheet":sheet,"row":row,"col":col,"value":value}));
    }
    (values.next().is_none() && old.get(a..)? == new.get(b..)?).then_some(())
}

fn coordinate(address: &str) -> Option<(usize, usize)> {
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
        assert!(delta(&formula, &formula).is_none());
        let chart = workbook(cell, "", Some("xl/charts/chart1.xml"));
        assert!(delta(&chart, &chart).is_none());
        assert!(delta(&baseline, b"broken zip").is_none());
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
