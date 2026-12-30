//! Encode common equation structures as editable Office Math.

use typst_library::foundations::{
    Content, SequenceElem, StyleChain, StyledElem, SymbolElem,
};
use typst_library::layout::HElem;
use typst_library::math::{
    AccentElem, AttachElem, BinomElem, ClassElem, EquationElem, FracElem, FracStyle,
    Limits, LimitsElem, LrElem, MatElem, MidElem, OpElem, OverbraceElem, OverlineElem,
    PrimesElem, RootElem, ScriptsElem, StretchElem, UnderbraceElem, UnderlineElem,
};
use typst_library::text::{SpaceElem, TextElem};
use xmlwriter::XmlWriter;

use crate::encode::escape;

/// Run the same traversal without emitting XML, so even an unsupported leaf
/// deep in an equation causes the whole expression to fall back atomically.
pub(crate) fn supported(body: &Content) -> bool {
    MathWriter(None).visit(body, StyleChain::default(), 0).is_some()
}

/// Conversion has already validated the equation with `supported`.
pub(crate) fn write(w: &mut XmlWriter, body: &Content) {
    w.start_element("m:oMath");
    MathWriter(Some(w)).visit(body, StyleChain::default(), 0).unwrap();
    w.end_element();
}

struct MathWriter<'a>(Option<&'a mut XmlWriter>);

impl MathWriter<'_> {
    fn start(&mut self, name: &str) {
        if let Some(w) = &mut self.0 {
            w.start_element(name);
        }
    }

    fn end(&mut self) {
        if let Some(w) = &mut self.0 {
            w.end_element();
        }
    }

    fn property(&mut self, name: &str, value: &str) {
        if let Some(w) = &mut self.0 {
            w.start_element(name);
            w.write_attribute("m:val", &escape(value));
            w.end_element();
        }
    }

    fn run(&mut self, text: &str, upright: bool) {
        if let Some(w) = &mut self.0 {
            w.start_element("m:r");
            if upright {
                w.start_element("m:rPr");
                w.start_element("m:sty");
                w.write_attribute("m:val", "p");
                w.end_element();
                w.end_element();
            }
            w.start_element("m:t");
            w.write_attribute("xml:space", "preserve");
            w.write_text(&escape(text));
            w.end_element();
            w.end_element();
        }
    }

    fn visit(&mut self, c: &Content, s: StyleChain, depth: usize) -> Option<()> {
        // Programmatically constructed expressions may exceed parser nesting.
        if depth >= 128 {
            return None;
        }
        let depth = depth + 1;
        if let Some(seq) = c.to_packed::<SequenceElem>() {
            for child in &seq.children {
                self.visit(child, s, depth)?;
            }
        } else if let Some(styled) = c.to_packed::<StyledElem>() {
            self.visit(&styled.child, s.chain(&styled.styles), depth)?;
        } else if let Some(eq) = c.to_packed::<EquationElem>() {
            self.visit(&eq.body, s, depth)?;
        } else if let Some(sym) = c.to_packed::<SymbolElem>() {
            self.run(&sym.text, s.get(EquationElem::italic) == Some(false));
        } else if let Some(text) = c.to_packed::<TextElem>() {
            self.run(&text.text, true);
        } else if let Some(op) = c.to_packed::<OpElem>() {
            self.run(&op.text.to_packed::<TextElem>()?.text, true);
        } else if c.is::<SpaceElem>()
            || c.to_packed::<HElem>().is_some_and(|h| h.weak.get(s))
        {
            // Office Math supplies inter-operator spacing.
        } else if let Some(lr) = c.to_packed::<LrElem>() {
            self.delimited(&lr.body, s, depth)?;
        } else if let Some(mid) = c.to_packed::<MidElem>() {
            self.visit(&mid.body, s, depth)?;
        } else if let Some(class) = c.to_packed::<ClassElem>() {
            self.visit(&class.body, s, depth)?;
        } else if let Some(stretch) = c.to_packed::<StretchElem>() {
            self.visit(&stretch.body, s, depth)?;
        } else if let Some(bin) = c.to_packed::<BinomElem>() {
            self.open_delimiter("(", ")", None);
            self.fraction("noBar", &bin.upper, &bin.lower, s, depth)?;
            self.end();
            self.end();
        } else if let Some(f) = c.to_packed::<FracElem>() {
            let kind = match f.style.get(s) {
                FracStyle::Vertical => "bar",
                FracStyle::Skewed => "skw",
                FracStyle::Horizontal => "lin",
            };
            self.fraction(kind, &f.num, std::slice::from_ref(&f.denom), s, depth)?;
        } else if let Some(root) = c.to_packed::<RootElem>() {
            let index = root.index.get_ref(s);
            self.start("m:rad");
            self.start("m:radPr");
            self.property("m:degHide", if index.is_none() { "1" } else { "0" });
            self.end();
            self.start("m:deg");
            if let Some(index) = index {
                self.visit(index, s, depth)?;
            }
            self.end();
            self.start("m:e");
            self.visit(&root.radicand, s, depth)?;
            self.end();
            self.end();
        } else if let Some(a) = c.to_packed::<AttachElem>() {
            self.attach(a, s, depth)?;
        } else if let Some(limits) = c.to_packed::<LimitsElem>() {
            self.visit(&limits.body, s, depth)?;
        } else if let Some(script) = c.to_packed::<ScriptsElem>() {
            self.visit(&script.body, s, depth)?;
        } else if let Some(p) = c.to_packed::<PrimesElem>() {
            self.run(
                match p.count {
                    1 => "′",
                    2 => "″",
                    3 => "‴",
                    4 => "⁗",
                    _ => return None,
                },
                false,
            );
        } else if let Some(a) = c.to_packed::<AccentElem>() {
            self.start("m:acc");
            self.start("m:accPr");
            self.property("m:chr", a.accent.0.encode_utf8(&mut [0; 4]));
            self.end();
            self.start("m:e");
            self.visit(&a.base, s, depth)?;
            self.end();
            self.end();
        } else if let Some(bar) = c.to_packed::<OverlineElem>() {
            self.bar(&bar.body, "top", s, depth)?;
        } else if let Some(bar) = c.to_packed::<UnderlineElem>() {
            self.bar(&bar.body, "bot", s, depth)?;
        } else if let Some(b) = c.to_packed::<OverbraceElem>() {
            self.brace(&b.body, b.annotation.get_ref(s).as_ref(), true, s, depth)?;
        } else if let Some(b) = c.to_packed::<UnderbraceElem>() {
            self.brace(&b.body, b.annotation.get_ref(s).as_ref(), false, s, depth)?;
        } else if let Some(mat) = c.to_packed::<MatElem>() {
            let cols = mat.rows.first()?.len();
            if cols == 0
                || mat.rows.iter().any(|row| row.len() != cols)
                || mat.augment.resolve(s).is_some()
            {
                return None;
            }
            let delim = mat.delim.get(s);
            let (mut open, mut close) = ([0; 4], [0; 4]);
            self.open_delimiter(
                delim.open().map_or("", |c| c.encode_utf8(&mut open)),
                delim.close().map_or("", |c| c.encode_utf8(&mut close)),
                None,
            );
            self.start("m:m");
            for row in &mat.rows {
                self.start("m:mr");
                for cell in row {
                    self.start("m:e");
                    self.visit(cell, s, depth)?;
                    self.end();
                }
                self.end();
            }
            self.end();
            self.end();
            self.end();
        } else {
            return None;
        }
        Some(())
    }

    fn slot(
        &mut self,
        name: &str,
        child: Option<&Content>,
        s: StyleChain,
        depth: usize,
    ) -> Option<()> {
        self.start(name);
        if let Some(child) = child {
            self.visit(child, s, depth)?;
        }
        self.end();
        Some(())
    }

    fn open_delimiter(&mut self, open: &str, close: &str, sep: Option<&str>) {
        self.start("m:d");
        self.start("m:dPr");
        self.property("m:begChr", open);
        if let Some(sep) = sep {
            self.property("m:sepChr", sep);
        }
        self.property("m:endChr", close);
        self.end();
        self.start("m:e");
    }

    fn delimited(&mut self, body: &Content, s: StyleChain, depth: usize) -> Option<()> {
        let Some(seq) = body.to_packed::<SequenceElem>() else {
            return self.visit(body, s, depth);
        };
        let mut parts = seq.children.iter().filter(|c| !c.is::<SpaceElem>());
        let Some(open) = parts.next().and_then(atom) else {
            return self.visit(body, s, depth);
        };
        let Some(close) = parts.next_back().and_then(atom) else {
            return self.visit(body, s, depth);
        };
        if !matches!(
            open,
            "(" | "[" | "{" | "⟦" | "|" | "∥" | "‖" | "〈" | "⟨" | "⌊" | "⌈"
        ) || close.chars().count() != 1
        {
            return self.visit(body, s, depth);
        }
        // Word uses a single separator glyph for all slots of a delimiter.
        let mut sep = None;
        for mid in parts.clone().filter_map(|c| c.to_packed::<MidElem>()) {
            let glyph = atom(&mid.body)?;
            if glyph.chars().count() != 1 || sep.is_some_and(|prev| prev != glyph) {
                return self.visit(body, s, depth);
            }
            sep = Some(glyph);
        }
        self.open_delimiter(open, close, sep);
        for part in parts {
            if part.is::<MidElem>() {
                self.end();
                self.start("m:e");
            } else {
                self.visit(part, s, depth)?;
            }
        }
        self.end();
        self.end();
        Some(())
    }

    fn fraction(
        &mut self,
        kind: &str,
        num: &Content,
        den: &[Content],
        s: StyleChain,
        depth: usize,
    ) -> Option<()> {
        self.start("m:f");
        self.start("m:fPr");
        self.property("m:type", kind);
        self.end();
        self.slot("m:num", Some(num), s, depth)?;
        self.start("m:den");
        for (i, child) in den.iter().enumerate() {
            if i > 0 {
                self.run(",", false);
            }
            self.visit(child, s, depth)?;
        }
        self.end();
        self.end();
        Some(())
    }

    fn bar(
        &mut self,
        body: &Content,
        pos: &str,
        s: StyleChain,
        depth: usize,
    ) -> Option<()> {
        self.start("m:bar");
        self.start("m:barPr");
        self.property("m:pos", pos);
        self.end();
        self.slot("m:e", Some(body), s, depth)?;
        self.end();
        Some(())
    }

    fn brace(
        &mut self,
        body: &Content,
        note: Option<&Content>,
        top: bool,
        s: StyleChain,
        depth: usize,
    ) -> Option<()> {
        if note.is_some() {
            self.start(if top { "m:limUpp" } else { "m:limLow" });
            self.start("m:e");
        }
        self.start("m:groupChr");
        self.start("m:groupChrPr");
        self.property("m:chr", if top { "⏞" } else { "⏟" });
        self.property("m:pos", if top { "top" } else { "bot" });
        self.property("m:vertJc", if top { "bot" } else { "top" });
        self.end();
        self.slot("m:e", Some(body), s, depth)?;
        self.end();
        if note.is_some() {
            self.end();
            self.slot("m:lim", note, s, depth)?;
            self.end();
        }
        Some(())
    }

    fn attach(&mut self, a: &AttachElem, s: StyleChain, depth: usize) -> Option<()> {
        let use_limits = a.base.is::<LimitsElem>()
            || a.base.to_packed::<OpElem>().is_some_and(|op| op.limits.get(s))
            || a.base.to_packed::<SymbolElem>().is_some_and(|sym| {
                sym.text
                    .chars()
                    .next()
                    .is_some_and(|ch| !matches!(Limits::for_char(ch), Limits::Never))
            });
        let mut lower = a.b.get_ref(s).as_ref();
        let mut upper = a.t.get_ref(s).as_ref();
        let mut sub = a.br.get_ref(s).as_ref();
        let mut sup = a.tr.get_ref(s).as_ref();
        if !use_limits {
            if sub.is_none() {
                sub = lower.take();
            }
            if sup.is_none() {
                sup = upper.take();
            }
        }
        // Word has distinct objects for scripts on each side. Wrap the
        // prescript and limits in the base of the right-hand script.
        let tag = match (sub, sup) {
            (Some(_), Some(_)) => Some("m:sSubSup"),
            (Some(_), None) => Some("m:sSub"),
            (None, Some(_)) => Some("m:sSup"),
            _ => None,
        };
        if let Some(tag) = tag {
            self.start(tag);
            self.start("m:e");
        }
        let bl = a.bl.get_ref(s).as_ref();
        let tl = a.tl.get_ref(s).as_ref();
        if bl.is_some() || tl.is_some() {
            self.start("m:sPre");
            self.slot("m:sub", bl, s, depth)?;
            self.slot("m:sup", tl, s, depth)?;
            self.start("m:e");
        }
        for (name, arg) in [("m:limLow", lower), ("m:limUpp", upper)] {
            if arg.is_some() {
                self.start(name);
                self.start("m:e");
            }
        }
        self.visit(&a.base, s, depth)?;
        for arg in [upper, lower].into_iter().flatten() {
            self.end();
            self.slot("m:lim", Some(arg), s, depth)?;
            self.end();
        }
        if bl.is_some() || tl.is_some() {
            self.end();
            self.end();
        }
        if tag.is_some() {
            self.end();
            for (name, arg) in [("m:sub", sub), ("m:sup", sup)] {
                if arg.is_some() {
                    self.slot(name, arg, s, depth)?;
                }
            }
            self.end();
        }
        Some(())
    }
}

fn atom(c: &Content) -> Option<&str> {
    if let Some(sym) = c.to_packed::<SymbolElem>() {
        Some(sym.text.as_str())
    } else {
        Some(c.to_packed::<TextElem>()?.text.as_str())
    }
}
