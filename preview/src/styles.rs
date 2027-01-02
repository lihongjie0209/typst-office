//! Visual-only workbook patches. Input, formula, and structural changes are
//! deliberately excluded; compare everything outside the accepted values.
use std::collections::BTreeMap;

use roxmltree::Node;
use serde_json::{Value, json};

use crate::xlsx::{coordinate, parse, unpack, worksheets};

const MAX_CHANGES: usize = 256;
type Colors = BTreeMap<usize, String>;

/// Compare packages only after the input patcher has declined the revision.
pub fn delta(old: &[u8], new: &[u8]) -> Option<Vec<Value>> {
    let mut old = unpack(old)?;
    let mut new = unpack(new)?;
    let (paths, _) = worksheets(&old)?;
    let before = old.remove("xl/styles.xml")?;
    let after = new.remove("xl/styles.xml")?;
    let fills = fill_changes(&before, &after)?;
    let mut changes = vec![];
    for (index, path) in paths.into_iter().enumerate() {
        sheet_changes(
            index + 1,
            &old.remove(&path)?,
            &new.remove(&path)?,
            &fills,
            &mut changes,
        )?;
    }
    if old != new
        || changes.is_empty()
        || old.keys().any(|key| {
            !matches!(
                key.as_str(),
                "[Content_Types].xml"
                    | "_rels/.rels"
                    | "xl/_rels/workbook.xml.rels"
                    | "xl/workbook.xml"
                    | "xl/sharedStrings.xml"
                    | "xl/theme/theme1.xml"
                    | "docProps/app.xml"
            )
        })
    {
        return None;
    }
    Some(changes)
}

// A single solid color can be shared by multiple cell formats. Resolve every
// reference using the unchanged xf table, never assume that fillId == styleId.
fn fill_changes(old: &str, new: &str) -> Option<Colors> {
    if old == new {
        return Some(Colors::new());
    }
    let a = parse(old)?;
    let b = parse(new)?;
    fn children<'a, 'b>(node: Node<'a, 'b>) -> impl Iterator<Item = Node<'a, 'b>> {
        node.children().filter(Node::is_element)
    }
    let fills_a = a.root_element().children().find(|n| n.has_tag_name("fills"))?;
    let fills_b = b.root_element().children().find(|n| n.has_tag_name("fills"))?;
    let mut changed = Colors::new();
    let (mut i, mut j) = (0, 0);
    for (id, (left, right)) in children(fills_a).zip(children(fills_b)).enumerate() {
        if old[left.range()] == new[right.range()] {
            continue;
        }
        if id < 2 {
            return None;
        }
        let x = solid_rgb(left)?;
        let y = solid_rgb(right)?;
        if old[i..x.start] != new[j..y.start] {
            return None;
        }
        changed.insert(id, new[y.start + 2..y.end].to_ascii_uppercase());
        i = x.end;
        j = y.end;
    }
    if old[i..] != new[j..] {
        return None;
    }
    let mut colors = Colors::new();
    for table in children(a.root_element())
        .filter(|n| n.has_tag_name("cellXfs") || n.has_tag_name("cellStyleXfs"))
    {
        for (s, xf) in children(table).enumerate() {
            let id = xf.attribute("fillId").unwrap_or("0").parse::<usize>().ok()?;
            if let Some(rgb) = changed.get(&id) {
                if !table.has_tag_name("cellXfs")
                    || !xf.has_tag_name("xf")
                    || s == 0
                    || xf.attribute("applyFill") != Some("1")
                {
                    return None;
                }
                colors.insert(s, rgb.clone());
            }
        }
    }
    (!colors.is_empty()).then_some(colors)
}

fn solid_rgb(fill: Node<'_, '_>) -> Option<std::ops::Range<usize>> {
    let pattern = fill.first_element_child()?;
    let fg = pattern.first_element_child()?;
    let rgb = fg.attribute_node("rgb")?;
    if !fill.has_tag_name("fill")
        || !pattern.has_tag_name("patternFill")
        || pattern.attribute("patternType") != Some("solid")
        || !fg.has_tag_name("fgColor")
        || fg.attributes().len() != 1
    {
        return None;
    }
    let value = rgb.value();
    (value.starts_with("FF")
        && value.len() == 8
        && value.bytes().all(|c| c.is_ascii_hexdigit())
        && rgb.range_value().len() == 8)
        .then(|| rgb.range_value())
}

#[derive(Default)]
struct Layout<'a> {
    // Unmodified spans between all allowed visual data. Keeping the spans
    // separate also checks the number and location of substituted fields.
    fixed: Vec<&'a str>,
    widths: BTreeMap<usize, f64>,
    heights: BTreeMap<usize, f64>,
}

fn geometry<'a>(xml: &'a str, root: Node<'_, '_>) -> Option<Layout<'a>> {
    let mut out = Layout::default();
    let mut offset = 0;
    for n in root.descendants().filter(Node::is_element) {
        let range = match n.tag_name().name() {
            "conditionalFormatting" | "autoFilter" | "extLst" | "sheetProtection" => {
                return None;
            }
            "cols" => {
                if n.parent_element() != Some(root) || n.attributes().len() != 0 {
                    return None;
                }
                for c in n.children().filter(Node::is_element) {
                    // Grouping adjacent equal-width columns is a writer detail.
                    if !c.has_tag_name("col")
                        || c.attributes().len() != 4
                        || c.attribute("customWidth") != Some("1")
                        || c.has_children()
                    {
                        return None;
                    }
                    let start = c.attribute("min")?.parse::<usize>().ok()?;
                    let end = c.attribute("max")?.parse::<usize>().ok()?;
                    let width = c.attribute("width")?.parse::<f64>().ok()?;
                    if start == 0
                        || start > end
                        || end > 16384
                        || !(1.0..=255.0).contains(&width)
                    {
                        return None;
                    }
                    for col in start..=end {
                        if out.widths.insert(col, width).is_some() {
                            return None;
                        }
                    }
                }
                n.range()
            }
            "row" => {
                if n.has_attribute("hidden") || n.has_attribute("s") {
                    return None;
                }
                let Some(attr) = n.attribute_node("ht") else { continue };
                let row = n.attribute("r")?.parse::<usize>().ok()?;
                let height = attr.value().parse::<f64>().ok()?;
                if !(1..=1048576).contains(&row)
                    || n.attribute("customHeight") != Some("1")
                    || !(6.0..=409.5).contains(&height)
                    || out.heights.insert(row, height).is_some()
                {
                    return None;
                }
                attr.range_value()
            }
            _ => continue,
        };
        out.fixed.push(xml.get(offset..range.start)?);
        offset = range.end;
    }
    out.fixed.push(xml.get(offset..)?);
    Some(out)
}

fn sheet_changes(
    sheet: usize,
    old: &str,
    new: &str,
    fills: &Colors,
    out: &mut Vec<Value>,
) -> Option<()> {
    let a = parse(old)?;
    let b = parse(new)?;
    let x = geometry(old, a.root_element())?;
    let y = geometry(new, b.root_element())?;
    if x.fixed != y.fixed {
        return None;
    }
    for (layout, before, after) in
        [("width", x.widths, y.widths), ("height", x.heights, y.heights)]
    {
        if before.len() != after.len() {
            return None;
        }
        for (index, size) in after {
            if before.get(&index)? != &size {
                if out.len() == MAX_CHANGES {
                    return None;
                }
                out.push(
                    json!({"sheet":sheet,"layout":layout,"index":index,"size":size}),
                );
            }
        }
    }
    if !fills.is_empty() {
        for cell in b.descendants().filter(|n| n.has_tag_name("c")) {
            let style = cell.attribute("s").unwrap_or("0").parse::<usize>().ok()?;
            if let Some(color) = fills.get(&style) {
                let (row, col) = coordinate(cell.attribute("r")?)?;
                if out.len() == MAX_CHANGES || cell.first_element_child().is_none() {
                    return None;
                }
                out.push(json!({"sheet":sheet,"layout":"fill","row":row,"col":col,"color":color}));
            }
        }
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHEET: &str = r#"<worksheet><cols><col min="1" max="2" width="12" customWidth="1"/></cols><sheetData><row r="2" ht="18" customHeight="1"><c r="A2" s="1"><v>5</v></c><c r="B2" s="2"><v>3</v></c></row></sheetData></worksheet>"#;
    const STYLES: &str = r#"<styleSheet><fills><fill/><fill/><fill><patternFill patternType="solid"><fgColor rgb="FFABCDEF"/></patternFill></fill></fills><cellXfs><xf/><xf applyFill="1" fillId="2"/><xf applyFill="1" fillId="2" fontId="2"/></cellXfs></styleSheet>"#;

    #[test]
    fn track_color_across_formats_and_regrouped_columns() {
        let next = STYLES.replace("FFABCDEF", "FF003399");
        let fills = fill_changes(STYLES, &next).unwrap();
        let sheet = SHEET.replace("ht=\"18\"", "ht=\"27.75\"").replace(
            "max=\"2\"",
            r#"max="1" width="16" customWidth="1"/><col min="2" max="2""#,
        );
        let mut out = vec![];
        sheet_changes(3, SHEET, &sheet, &fills, &mut out).unwrap();
        assert_eq!(
            out,
            vec![
                json!({"sheet":3,"layout":"width","index":1,"size":16.0}),
                json!({"sheet":3,"layout":"height","index":2,"size":27.75}),
                json!({"sheet":3,"layout":"fill","row":2,"col":1,"color":"003399"}),
                json!({"sheet":3,"layout":"fill","row":2,"col":2,"color":"003399"}),
            ]
        );
    }

    #[test]
    fn reject_structural_mixed_and_out_of_bounds_edits() {
        for sheet in [
            SHEET.replace(">5<", ">6<"),
            SHEET.replace("max=\"2\"", "max=\"3\""),
            SHEET.replace("ht=\"18\"", "ht=\"5\""),
            SHEET.replace("width=\"12\"", "width=\"256\""),
            SHEET.replace("ht=\"18\"", "hidden=\"1\" ht=\"18\""),
            SHEET.replace("s=\"1\"", "s=\"2\""),
        ] {
            assert!(
                sheet_changes(1, SHEET, &sheet, &Colors::new(), &mut vec![]).is_none()
            );
        }
        for styles in [
            STYLES.replace("FFABCDEF", "80003399"),
            STYLES.replace("FFABCDEF", "FF123456").replace("solid", "darkGrid"),
            STYLES.replace("fontId=\"2\"", "fontId=\"3\""),
        ] {
            assert!(fill_changes(STYLES, &styles).is_none());
        }
        let sheet = SHEET.replace("max=\"2\"", "max=\"257\"");
        assert!(
            sheet_changes(
                1,
                &sheet,
                &sheet.replace("12", "17"),
                &Colors::new(),
                &mut vec![]
            )
            .is_none()
        );
    }
}
