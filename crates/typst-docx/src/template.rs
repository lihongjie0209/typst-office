//! Import only paragraph and character formatting from a reference DOCX.
//! Rebuild the styles part so relationships and package-dependent content
//! (numbering, sections, fields, macros, etc.) cannot enter the output.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Cursor, Read};

use roxmltree::{Document, Node, ParsingOptions};
use xmlwriter::{Indent, Options, XmlWriter};
use zip::ZipArchive;

use crate::encode::escape;

const WORD: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const STRICT: &str = "http://purl.oclc.org/ooxml/wordprocessingml/main";
const MAX_STYLES: u64 = 4 * 1024 * 1024;

pub(crate) fn merge(template: &[u8], defaults: &str) -> Result<String, String> {
    if template.len() > 64 * 1024 * 1024 {
        return Err("reference DOCX exceeds 64 MiB".into());
    }
    let mut zip = ZipArchive::new(Cursor::new(template))
        .map_err(|e| format!("invalid reference DOCX ({e})"))?;
    let entry = zip
        .by_name("word/styles.xml")
        .map_err(|e| format!("cannot open word/styles.xml ({e})"))?;
    let size = entry.size();
    if size > MAX_STYLES {
        return Err("word/styles.xml exceeds 4 MiB".into());
    }
    let mut xml = String::new();
    entry
        .take(MAX_STYLES + 1)
        .read_to_string(&mut xml)
        .map_err(|e| format!("cannot read word/styles.xml ({e})"))?;
    if xml.len() as u64 != size || xml.contains("<!DOCTYPE") {
        return Err("invalid word/styles.xml".into());
    }

    let mut sheet = Styles::default();
    sheet.import(defaults)?;
    sheet.import(&xml)?;
    sheet.write()
}

#[derive(Default)]
struct Styles {
    defaults: Property,
    styles: BTreeMap<String, Property>,
}

impl Styles {
    fn import(&mut self, xml: &str) -> Result<(), String> {
        let options = ParsingOptions {
            allow_dtd: false,
            nodes_limit: 100_000,
            ..ParsingOptions::default()
        };
        let doc = Document::parse_with_options(xml, options)
            .map_err(|e| format!("invalid word/styles.xml ({e})"))?;
        let root = doc.root_element();
        let ns = root.tag_name().namespace().ok_or("missing Word namespace")?;
        if !matches!(ns, WORD | STRICT) || !root.has_tag_name((ns, "styles")) {
            return Err("expected Word styles in word/styles.xml".into());
        }

        // Resolve all IDs first: a style may refer to one declared later, and
        // localized Word versions often use numeric IDs for built-in styles.
        let mut ids = BTreeMap::new();
        let mut seen = BTreeSet::new();
        for node in root.children().filter(|n| n.has_tag_name((ns, "style"))) {
            let kind = node.attribute((ns, "type")).unwrap_or("paragraph");
            if !matches!(kind, "paragraph" | "character") {
                continue;
            }
            let id = node
                .attribute((ns, "styleId"))
                .filter(|id| !id.is_empty())
                .ok_or("missing style ID in word/styles.xml")?;
            let name = node
                .children()
                .find(|n| n.has_tag_name((ns, "name")))
                .and_then(|n| n.attribute((ns, "val")))
                .unwrap_or("");
            let key = if kind == "paragraph" {
                canonical(id).or_else(|| canonical(name)).unwrap_or_else(|| {
                    if matches!(
                        node.attribute((ns, "default")),
                        Some("1" | "on" | "true")
                    ) {
                        "Normal"
                    } else {
                        id
                    }
                })
            } else {
                id
            };
            if ids.insert(id, key).is_some() || !seen.insert(key) {
                return Err(format!("duplicate style ID in word/styles.xml ({id})"));
            }
        }

        for node in root.children().filter(|n| n.is_element()) {
            if node.has_tag_name((ns, "docDefaults")) {
                self.defaults.overlay(node, ns, &ids);
            } else if node.has_tag_name((ns, "style"))
                && let Some(id) = node.attribute((ns, "styleId"))
                && let Some(&key) = ids.get(id)
            {
                let style = self.styles.entry(key.to_owned()).or_default();
                let kind = node.attribute((ns, "type")).unwrap_or("paragraph");
                if style.attrs.get("type").is_some_and(|t| t != kind) {
                    return Err(format!("conflicting style types for {key}"));
                }
                style.overlay(node, ns, &ids);
                style.attrs.insert("type".into(), kind.into());
                style.attrs.insert("styleId".into(), key.into());
                if kind == "paragraph" {
                    if key == "Normal" {
                        style.attrs.insert("default".into(), "1".into());
                    } else {
                        style.attrs.remove("default");
                    }
                }
            }
        }
        Ok(())
    }

    fn write(mut self) -> Result<String, String> {
        // Ignore references to omitted styles, and refuse cyclic inheritance.
        let ids: BTreeSet<_> = self.styles.keys().cloned().collect();
        for style in self.styles.values_mut() {
            style.children.retain(|&name, child| {
                !matches!(name, "basedOn" | "next" | "link")
                    || child.attrs.get("val").is_some_and(|id| ids.contains(id))
            });
        }
        let mut checked = BTreeSet::<&String>::new();
        for id in self.styles.keys() {
            let mut path = BTreeSet::new();
            let mut current = Some(id);
            while let Some(key) = current {
                if checked.contains(key) {
                    break;
                }
                if !path.insert(key) {
                    return Err("cyclic style inheritance in word/styles.xml".into());
                }
                current = self.styles[key]
                    .children
                    .get("basedOn")
                    .and_then(|p| p.attrs.get("val"));
            }
            checked.extend(path);
        }

        let mut w =
            XmlWriter::new(Options { indent: Indent::None, ..Options::default() });
        w.write_declaration();
        w.start_element("w:styles");
        w.write_attribute("xmlns:w", WORD);
        if !self.defaults.children.is_empty() {
            self.defaults.write(&mut w, "docDefaults");
        }
        for style in self.styles.values() {
            style.write(&mut w, "style");
        }
        Ok(w.end_document())
    }
}

fn canonical(name: &str) -> Option<&str> {
    let name = name.split_whitespace().collect::<String>().to_ascii_lowercase();
    match name.as_str() {
        "normal" | "正文" | "標準" => Some("Normal"),
        "caption" | "题注" | "題注" => Some("Caption"),
        "title" | "标题" | "標題" => Some("Title"),
        _ => {
            let suffix = ["heading", "标题", "標題"]
                .into_iter()
                .find_map(|p| name.strip_prefix(p))?;
            let [level @ b'1'..=b'9'] = suffix.as_bytes() else { return None };
            Some(
                [
                    "Heading1", "Heading2", "Heading3", "Heading4", "Heading5",
                    "Heading6", "Heading7", "Heading8", "Heading9",
                ][(level - b'1') as usize],
            )
        }
    }
}

/// A property is merged attribute by attribute, preserving e.g. outline
/// levels and spacing values not explicitly specified in the reference file.
#[derive(Default)]
struct Property {
    attrs: BTreeMap<String, String>,
    children: BTreeMap<&'static str, Property>,
}

impl Property {
    fn overlay(&mut self, node: Node, ns: &str, ids: &BTreeMap<&str, &str>) {
        let name = node.tag_name().name();
        for attr in node.attributes().filter(|a| a.namespace() == Some(ns)) {
            let mut value = attr.value();
            if attr.name() == "val" && matches!(name, "basedOn" | "next" | "link") {
                value = ids.get(value).copied().unwrap_or(value);
            }
            self.attrs.insert(attr.name().into(), value.into());
        }
        for child in node.children().filter(|n| n.is_element()) {
            if let Some(key) = allowed(name)
                .split_ascii_whitespace()
                .find(|&key| child.has_tag_name((ns, key)))
            {
                self.children.entry(key).or_default().overlay(child, ns, ids);
            }
        }
    }

    fn write(&self, w: &mut XmlWriter, name: &str) {
        w.start_element(&format!("w:{name}"));
        for (key, value) in &self.attrs {
            w.write_attribute(&format!("w:{key}"), &escape(value));
        }
        for key in allowed(name).split_ascii_whitespace() {
            if let Some(child) = self.children.get(key) {
                child.write(w, key);
            }
        }
        w.end_element();
    }
}

/// Allowed child properties in `WordprocessingML` schema order. Restricting
/// the hierarchy also bounds recursion independently of the input XML.
fn allowed(parent: &str) -> &'static str {
    match parent {
        "docDefaults" => "rPrDefault pPrDefault",
        "rPrDefault" => "rPr",
        "pPrDefault" => "pPr",
        "style" => {
            "name aliases basedOn next link autoRedefine hidden uiPriority \
            semiHidden unhideWhenUsed qFormat locked pPr rPr"
        }
        "pPr" => {
            "keepNext keepLines pageBreakBefore widowControl suppressLineNumbers \
            pBdr shd suppressAutoHyphens kinsoku wordWrap overflowPunct topLinePunct \
            autoSpaceDE autoSpaceDN bidi adjustRightInd snapToGrid spacing ind \
            contextualSpacing mirrorIndents suppressOverlap jc textDirection \
            textAlignment textboxTightWrap outlineLvl"
        }
        "pBdr" => "top left bottom right between bar",
        "rPr" => {
            "rFonts b bCs i iCs caps smallCaps strike dstrike outline shadow \
            emboss imprint noProof snapToGrid vanish webHidden color spacing w kern \
            position sz szCs highlight u effect bdr shd fitText vertAlign rtl cs em \
            lang eastAsianLayout specVanish oMath"
        }
        _ => "",
    }
}

/// Style names can only be resolved at export time, when the CLI or library
/// caller may provide a reference file.
#[derive(Default)]
pub(crate) struct Requests {
    pub source: Option<typst_syntax::Spanned<typst_library::foundations::Bytes>>,
    pub names: Vec<typst_syntax::Spanned<typst_library::foundations::Str>>,
}

impl Requests {
    pub fn resolve(
        &self,
        reference: Option<&[u8]>,
        mut styles: String,
    ) -> typst_library::diag::SourceResult<(String, Vec<String>)> {
        use typst_library::diag::{At, bail};
        use typst_syntax::Span;

        let reference = match (&self.source, reference) {
            (Some(src), Some(_)) => bail!(
                src.span,
                "cannot combine docx.template with an external DOCX template"
            ),
            (Some(src), None) => Some((src.v.as_slice(), src.span)),
            (None, bytes) => bytes.map(|b| (b, Span::detached())),
        };
        if let Some((bytes, span)) = reference {
            styles = merge(bytes, &styles)
                .map_err(|err| format!("invalid DOCX template ({err})"))
                .at(span)?;
        }
        if self.names.is_empty() {
            return Ok((styles, vec![]));
        }
        let tree = Document::parse(&styles)
            .map_err(|e| e.to_string())
            .at(Span::detached())?;
        let mut ids = BTreeSet::new();
        let mut names = BTreeMap::new();
        for node in tree
            .root_element()
            .children()
            .filter(|n| n.has_tag_name((WORD, "style")))
        {
            if node.attribute((WORD, "type")) != Some("paragraph") {
                continue;
            }
            let Some(id) = node.attribute((WORD, "styleId")) else { continue };
            ids.insert(id);
            if let Some(name) = node
                .children()
                .find(|n| n.has_tag_name((WORD, "name")))
                .and_then(|n| n.attribute((WORD, "val")))
            {
                names.insert(name, id);
            }
        }
        let mut resolved = Vec::with_capacity(self.names.len());
        for requested in &self.names {
            let key = requested.v.as_str();
            let Some(id) = ids.get(key).copied().or_else(|| names.get(key).copied())
            else {
                bail!(requested.span, "unknown DOCX paragraph style `{key}`");
            };
            resolved.push(id.to_owned());
        }
        Ok((styles, resolved))
    }
}
