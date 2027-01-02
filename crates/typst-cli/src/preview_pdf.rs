//! Source anchors for read-only paged previews.

use serde_json::{Value, json};
use typst::World;
use typst::layout::{Frame, FrameItem, Point, Rect, Size, Transform};
use typst::syntax::{Source, Span, VirtualRoot};
use typst_layout::PagedDocument;

// Keep the optional index bounded even for generated books and repeated content.
const MAX_LOCATIONS: usize = 32_768;
const MAX_PATH_BYTES: usize = 1024;

pub(crate) fn locations(world: &dyn World, document: &PagedDocument) -> Value {
    let mut entries = Vec::new();
    for (index, page) in document.pages().iter().enumerate() {
        if entries.len() >= MAX_LOCATIONS {
            break;
        }
        let size = page.frame.size();
        if [size.x, size.y]
            .iter()
            .all(|v| v.to_pt().is_finite() && v.to_pt() > 0.0)
        {
            let mut map = PageMap {
                world,
                page: index + 1,
                size,
                entries: &mut entries,
            };
            map.visit(
                &page.frame,
                Transform::identity(),
                Rect::from_pos_size(Point::zero(), size),
                0,
            );
        }
    }
    Value::Array(entries)
}

struct PageMap<'a> {
    world: &'a dyn World,
    page: usize,
    size: Size,
    entries: &'a mut Vec<Value>,
}

impl PageMap<'_> {
    fn visit(&mut self, frame: &Frame, transform: Transform, clip: Rect, depth: usize) {
        if depth > 128 {
            return;
        }
        for (pos, item) in frame.items() {
            if self.entries.len() >= MAX_LOCATIONS {
                return;
            }
            let local = transform.pre_concat(Transform::translate(pos.x, pos.y));
            match item {
                FrameItem::Group(group) => {
                    // Group clips are in the parent's axes, before the group transform.
                    let clip = match &group.clip {
                        Some(curve) => {
                            let Some(bounds) = visible(curve.bbox(None), local, clip)
                            else {
                                continue;
                            };
                            bounds
                        }
                        None => clip,
                    };
                    self.visit(
                        &group.frame,
                        local.pre_concat(group.transform),
                        clip,
                        depth + 1,
                    );
                }
                FrameItem::Text(text) => {
                    let mut cursor = Point::zero();
                    // A shaped run can combine multiple source nodes. Keep one
                    // anchor per contiguous span on each line, including RTL runs.
                    for run in text.glyphs.chunk_by(|a, b| a.span.0 == b.span.0) {
                        if self.entries.len() >= MAX_LOCATIONS {
                            return;
                        }
                        let mut min = cursor;
                        let mut max = cursor;
                        let mut offset = u16::MAX;
                        for glyph in run {
                            offset = offset.min(glyph.span.1);
                            let start = cursor
                                + Point::new(
                                    glyph.x_offset.at(text.size),
                                    -glyph.y_offset.at(text.size),
                                );
                            let advance = Point::new(
                                glyph.x_advance.at(text.size),
                                -glyph.y_advance.at(text.size),
                            );
                            cursor += advance;
                            min = min.min(start).min(start + advance);
                            max = max.max(start).max(start + advance);
                        }
                        min.y -= text.size * 0.8;
                        max.y += text.size * 0.2;
                        if let Some(rect) = visible(Rect::new(min, max), local, clip) {
                            self.record(run[0].span.0, offset, rect);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn record(&mut self, span: Span, offset: u16, rect: Rect) {
        let Some(id) = span.id() else { return };
        let file = id.vpath().get_without_slash();
        if !matches!(id.root(), VirtualRoot::Project)
            || file.is_empty()
            || file.len() > MAX_PATH_BYTES
            || file.starts_with('<')
        {
            return;
        }
        let Ok(source) = self.world.source(id) else { return };
        let Some((line, column)) = position(&source, span, offset) else { return };
        self.entries.push(json!({
            "file": file, "line": line, "column": column, "page": self.page,
            "x": rect.min.x / self.size.x, "y": rect.min.y / self.size.y,
            "w": rect.size().x / self.size.x, "h": rect.size().y / self.size.y,
        }));
    }
}

fn position(source: &Source, span: Span, offset: u16) -> Option<(usize, usize)> {
    let node = source.find(span)?;
    let mut byte = node.offset();
    if node.kind().is_text_like() {
        let candidate = byte + usize::from(offset);
        if candidate < node.range().end && source.text().is_char_boundary(candidate) {
            byte = candidate;
        }
    }
    let (line, column) = source.lines().byte_to_line_column(byte)?;
    Some((line + 1, column + 1))
}

// Transform all four corners for rotated, mirrored and skewed groups.
fn visible(rect: Rect, transform: Transform, clip: Rect) -> Option<Rect> {
    let a = rect.min.transform(transform);
    let b = rect.max.transform(transform);
    let c = Point::new(rect.min.x, rect.max.y).transform(transform);
    let d = Point::new(rect.max.x, rect.min.y).transform(transform);
    let min = a.min(b).min(c).min(d).max(clip.min);
    let max = a.max(b).max(c).max(d).min(clip.max);
    (min.x < max.x && min.y < max.y).then_some(Rect::new(min, max))
}

#[cfg(test)]
mod tests {
    use super::*;
    use typst::layout::{Abs, Angle};

    #[test]
    fn rotated_bounds_are_clipped_in_page_space() {
        let pt = |x, y| Point::new(Abs::pt(x), Abs::pt(y));
        let clip = Rect::new(Point::zero(), pt(100., 100.));
        let transform = Transform::translate(Abs::pt(5.), Abs::pt(70.))
            .pre_concat(Transform::rotate(Angle::deg(90.)));
        let rect = Rect::new(Point::zero(), pt(40., 10.));
        let bounds = visible(rect, transform, clip).unwrap();
        assert_eq!(bounds.min, pt(0., 70.));
        assert!((bounds.max.x.to_pt() - 5.).abs() < 1e-10);
        assert_eq!(bounds.max.y, Abs::pt(100.));
        assert!(
            visible(rect, Transform::translate(Abs::pt(120.), Abs::zero()), clip)
                .is_none()
        );
    }

    #[test]
    fn byte_offsets_become_one_based_unicode_columns() {
        let source = Source::new(
            typst::syntax::FileId::new_for_test("index.typ"),
            "first\n汉字abc",
        );
        let node = source.root().children().last().unwrap();
        assert_eq!(position(&source, node.span(), 6), Some((2, 3)));
        assert_eq!(position(&source, node.span(), 1), Some((2, 1)));
    }
}
