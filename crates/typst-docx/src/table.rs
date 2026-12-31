//! Map resolved Typst grid tracks and cell styles to Word table properties.
use typst_library::foundations::{Fold, Resolve, StyleChain};
use typst_library::layout::resolve::{Cell, CellGrid, Line, LinePosition};
use typst_library::layout::{Abs, AlignElem, FixedAlignment, Sides, Size, Sizing};
use typst_library::model::TableCell;
use typst_library::text::TextElem;
use typst_library::visualize::{Paint, Stroke};
use xmlwriter::XmlWriter;

/// Table dimensions are stored in twentieths of a point. Word sizes auto
/// columns from their contents, starting at the same weight as a 1fr track.
#[derive(Debug, Clone)]
pub(crate) struct TableLayout {
    tracks: Vec<(u32, bool)>,
    pub rows: Vec<RowLayout>,
}

#[derive(Debug, Clone)]
pub(crate) struct RowLayout {
    height: Option<Abs>,
    // A cumulative height for resolving percentage insets on spanning cells.
    bottom: Abs,
    cant_split: bool,
    pub keep_next: bool,
}

impl RowLayout {
    pub fn write(&self, w: &mut XmlWriter, header: bool) {
        if !self.cant_split && self.height.is_none() && !header {
            return;
        }
        w.start_element("w:trPr");
        if self.cant_split {
            w.start_element("w:cantSplit");
            w.end_element();
        }
        if let Some(height) = self.height {
            w.start_element("w:trHeight");
            w.write_attribute("w:val", &twips(height));
            w.write_attribute("w:hRule", "exact");
            w.end_element();
        }
        if header {
            w.start_element("w:tblHeader");
            w.end_element();
        }
        w.end_element();
    }
}

impl TableLayout {
    pub fn new(grid: &CellGrid, styles: StyleChain, available: Abs) -> Self {
        let step = if grid.has_gutter { 2 } else { 1 };
        let tracks = grid.cols.iter().step_by(step);
        let mut remaining = available;
        let mut total = 0.;
        for &track in tracks.clone() {
            match track {
                Sizing::Rel(len) => {
                    remaining -=
                        len.resolve(styles).relative_to(available).max(Abs::zero());
                }
                Sizing::Fr(fr) => total += fr.get().max(0.),
                Sizing::Auto => total += 1.,
            }
        }
        let unit =
            if total > 0. { remaining.max(Abs::zero()) / total } else { Abs::zero() };
        let tracks = tracks
            .map(|&track| {
                let width = match track {
                    Sizing::Rel(len) => len.resolve(styles).relative_to(available),
                    Sizing::Fr(fr) => unit * fr.get(),
                    Sizing::Auto => unit,
                };
                (twips(width).max(1), track.is_auto())
            })
            .collect();
        let page_height = crate::page::Page::new(styles).area().y;
        let mut bottom = Abs::zero();
        let mut rows: Vec<_> = grid
            .rows
            .iter()
            .step_by(step)
            .map(|&row| {
                let height = match row {
                    Sizing::Rel(length) => Some(
                        length.resolve(styles).relative_to(page_height).max(Abs::zero()),
                    ),
                    // Leave auto and fractional rows flexible so Word can grow
                    // them as their contents reflow.
                    Sizing::Auto | Sizing::Fr(_) => None,
                };
                // Estimate one line for percentage insets when Word determines height.
                bottom += height.unwrap_or_else(|| styles.resolve(TextElem::size));
                RowLayout {
                    height,
                    bottom,
                    cant_split: false,
                    keep_next: false,
                }
            })
            .collect();

        // Word controls splitting at row granularity. An unbreakable cell
        // protects every row in its span and keeps those rows together.
        let count = grid.non_gutter_column_count();
        for (index, entry) in grid.entries.iter().enumerate() {
            if let Some(cell) = entry.as_cell()
                && !cell.breakable
            {
                let start = index / count;
                let end = start + cell.rowspan.get();
                for (offset, row) in rows[start..end].iter_mut().enumerate() {
                    row.cant_split = true;
                    row.keep_next |= offset + 1 < cell.rowspan.get();
                }
            }
        }
        Self { tracks, rows }
    }

    pub fn write(&self, w: &mut XmlWriter) {
        let auto = self.tracks.iter().any(|&(_, auto)| auto);
        let total = self.tracks.iter().map(|&(width, _)| width).sum();
        w.start_element("w:tblPr");
        dimension(w, "w:tblW", total, self.tracks.iter().all(|&(_, auto)| auto));
        w.start_element("w:tblLayout");
        w.write_attribute("w:type", if auto { "autofit" } else { "fixed" });
        w.end_element();
        w.end_element();
        w.start_element("w:tblGrid");
        for &(width, _) in &self.tracks {
            w.start_element("w:gridCol");
            w.write_attribute("w:w", &width);
            w.end_element();
        }
        w.end_element();
    }
}

fn twips(value: Abs) -> u32 {
    (value.to_pt() * 20.).round().clamp(0., 31680.) as u32
}

fn dimension(w: &mut XmlWriter, name: &str, value: u32, auto: bool) {
    w.start_element(name);
    w.write_attribute("w:type", if auto { "auto" } else { "dxa" });
    w.write_attribute("w:w", &if auto { 0 } else { value });
    w.end_element();
}

fn rgb(paint: &Paint) -> Option<String> {
    match paint {
        Paint::Solid(color) => Some(color.to_hex()[1..7].to_ascii_uppercase()),
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq)]
struct Border {
    size: u8,
    color: Option<String>,
    dashed: bool,
}

impl Border {
    fn new(stroke: &Stroke<Abs>) -> Option<Self> {
        let stroke = stroke.clone().unwrap_or_default();
        let points = stroke.thickness.to_pt();
        (points > 0.).then(|| Self {
            size: (8. * points).round().clamp(2., 96.) as u8,
            color: rgb(&stroke.paint),
            dashed: stroke.dash.is_some(),
        })
    }
}

/// Explicit horizontal or vertical rules take precedence over a cell's own border.
fn rule(lines: &[Vec<Line>], index: usize, at: usize, border: &mut Option<Border>) {
    if let Some(line) = lines.get(index).and_then(|lines| {
        lines.iter().rev().find(|line| {
            line.position == LinePosition::Before
                && line.start <= at
                && line.end.is_none_or(|end| at < end.get())
        })
    }) {
        *border = line.stroke.as_deref().and_then(Border::new);
    }
}

#[derive(Debug, Clone)]
pub(crate) struct CellStyle {
    width: u32,
    auto: bool,
    borders: Sides<Option<Border>>,
    fill: Option<String>,
    insets: Sides<u32>,
    pub horizontal: &'static str,
    vertical: &'static str,
}

impl CellStyle {
    pub fn new(
        cell: &Cell,
        grid: &CellGrid,
        layout: &TableLayout,
        x: usize,
        y: usize,
        styles: StyleChain,
    ) -> Self {
        let end = x + cell.colspan.get();
        let tracks = &layout.tracks[x..end];
        let width = tracks.iter().map(|&(width, _)| width).sum();
        let auto = tracks.iter().all(|&(_, auto)| auto);
        let mut borders = cell
            .stroke
            .as_ref()
            .map(|stroke| stroke.as_deref().and_then(Border::new));
        rule(&grid.vlines, x, y, &mut borders.left);
        rule(&grid.vlines, end, y, &mut borders.right);
        rule(&grid.hlines, y, x, &mut borders.top);
        rule(&grid.hlines, y + cell.rowspan.get(), x, &mut borders.bottom);
        let mut align = styles.get(AlignElem::alignment);
        let mut insets = Sides::splat(0);
        if let Some(elem) = cell.body.to_packed::<TableCell>() {
            if let Some(custom) = elem.align.get(styles).custom() {
                align = custom.fold(align);
            }
            if let Some(local) = elem.body.to_packed::<AlignElem>() {
                align = local.alignment.get(styles).fold(align);
            }
            let cell_width = Abs::pt(f64::from(width) / 20.);
            // Vertical percentages refer to this cell's entire row span,
            // not to the page height. Side overrides are folded by Typst
            // before this point, including the table's inherited insets.
            let top = if y == 0 { Abs::zero() } else { layout.rows[y - 1].bottom };
            let bottom = layout.rows[y + cell.rowspan.get() - 1].bottom;
            let size = Size::new(cell_width, bottom - top);
            insets = elem
                .inset
                .get(styles)
                .unwrap_or_default()
                .map(|side| side.unwrap_or_default())
                .resolve(styles)
                .relative_to(size)
                .map(twips);
        }
        let align = align.resolve(styles);
        Self {
            width,
            auto,
            borders,
            insets,
            fill: cell.fill.as_ref().and_then(rgb),
            horizontal: match align.x {
                FixedAlignment::Start => "left",
                FixedAlignment::Center => "center",
                FixedAlignment::End => "right",
            },
            vertical: match align.y {
                FixedAlignment::Start => "top",
                FixedAlignment::Center => "center",
                FixedAlignment::End => "bottom",
            },
        }
    }

    pub fn content_width(&self) -> Abs {
        Abs::pt(
            f64::from(self.width.saturating_sub(self.insets.left + self.insets.right))
                / 20.,
        )
    }

    pub fn write_width(&self, w: &mut XmlWriter) {
        dimension(w, "w:tcW", self.width, self.auto);
    }

    pub fn write_style(&self, w: &mut XmlWriter) {
        let edges = ["w:top", "w:left", "w:bottom", "w:right"];
        let b = &self.borders;
        w.start_element("w:tcBorders");
        for (name, border) in
            edges.into_iter().zip([&b.top, &b.left, &b.bottom, &b.right])
        {
            w.start_element(name);
            if let Some(border) = border {
                w.write_attribute(
                    "w:val",
                    if border.dashed { "dashed" } else { "single" },
                );
                w.write_attribute("w:sz", &border.size);
                w.write_attribute("w:color", border.color.as_deref().unwrap_or("auto"));
            } else {
                w.write_attribute("w:val", "nil");
            }
            w.end_element();
        }
        w.end_element();
        if let Some(fill) = &self.fill {
            w.start_element("w:shd");
            w.write_attribute("w:val", "clear");
            w.write_attribute("w:fill", fill);
            w.end_element();
        }
        let i = self.insets;
        w.start_element("w:tcMar");
        for (name, value) in edges.into_iter().zip([i.top, i.left, i.bottom, i.right]) {
            dimension(w, name, value, false);
        }
        w.end_element();
        w.start_element("w:vAlign");
        w.write_attribute("w:val", self.vertical);
        w.end_element();
    }
}
