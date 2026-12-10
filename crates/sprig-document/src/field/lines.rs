//! Where a text area's characters are on its lines, from its text box's laid out paragraph: a caret's place,
//! the character a point lands on, and the lines' starts and ends. A text ending in a line break has one more,
//! empty line under its last, where a caret after the break goes.

use sprig_dom::NodeId;
use sprig_layout::{LayoutResult, TextLayout};
use sprig_text::Glyph;

/// One line of a text box: where its bytes start, and its top, height and left (where a caret at its start
/// goes), in pixels from the box's padding edge.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Row {
    pub start: usize,
    pub top: f32,
    pub height: f32,
    pub left: f32,
}

/// A text box's lines, with the empty one after a final line break.
pub(super) struct Rows<'a> {
    /// The paragraph, when the box has text.
    text: Option<&'a TextLayout>,
    /// The text laid out (empty without a paragraph).
    shown: &'a str,
    /// The box's padding edge, in page pixels.
    origin: (f32, f32),
    /// Whether the text ends in a line break the paragraph has no line after.
    trailing: bool,
    /// How tall an empty box's line is.
    empty_height: f32,
}

impl<'a> Rows<'a> {
    pub fn of(layout: &'a LayoutResult, inner: NodeId) -> Option<Self> {
        let b = layout.box_of(inner)?;
        let pad = b.padding_box();
        let text = layout
            .texts
            .iter()
            .find(|t| t.owner == inner)
            .filter(|t| !t.paragraph.lines.is_empty());
        let shown: &str = text.map_or("", |t| &t.content.text);
        let trailing = shown.ends_with('\n')
            && text.is_some_and(|t| t.paragraph.lines.last().is_some_and(|l| l.range.start < shown.len()));
        Some(Rows {
            text,
            shown,
            origin: (pad.x, pad.y),
            trailing,
            empty_height: b.content_box().h,
        })
    }

    /// How many lines there are; one, empty, without text.
    pub fn count(&self) -> usize {
        self.text
            .map_or(1, |t| t.paragraph.lines.len() + usize::from(self.trailing))
    }

    pub fn get(&self, i: usize) -> Row {
        let Some(t) = self.text else {
            return Row {
                start: 0,
                top: 0.0,
                height: self.empty_height,
                left: 0.0,
            };
        };
        let lines = &t.paragraph.lines;
        let (dx, dy) = (t.rect.x - self.origin.0, t.rect.y - self.origin.1);
        let (l, below) = match lines.get(i) {
            Some(l) => (l, false),
            None => (&lines[lines.len() - 1], true),
        };
        Row {
            start: if below { self.shown.len() } else { l.range.start },
            top: dy + l.top + if below { l.height } else { 0.0 },
            height: l.height,
            left: dx + t.shift(l) + l.x,
        }
    }

    /// The line byte `at` is on: the last that starts at or before it.
    pub fn row_of(&self, at: usize) -> usize {
        (1..self.count())
            .take_while(|&i| self.get(i).start <= at)
            .last()
            .unwrap_or(0)
    }

    /// The line `y` pixels down from the box's padding edge is on: the first whose bottom is below it, or the
    /// last.
    pub fn row_at(&self, y: f32) -> usize {
        let n = self.count();
        (0..n)
            .find(|&i| {
                let r = self.get(i);
                y < r.top + r.height
            })
            .unwrap_or(n - 1)
    }

    /// Where a caret at byte `at` is drawn: its x, and its line's top and height.
    pub fn caret(&self, at: usize) -> (f32, f32, f32) {
        let i = self.row_of(at);
        let row = self.get(i);
        let (shift, glyphs) = self.glyphs(i);
        let end = self.row_end(i);
        let mut last = None::<f32>;
        for g in glyphs {
            let c = g.cluster as usize;
            if at < end && c >= at {
                return (g.x + shift, row.top, row.height);
            }
            if c < end {
                last = Some(last.map_or(g.x + shift + g.advance, |e| e.max(g.x + shift + g.advance)));
            }
        }
        (last.unwrap_or(row.left), row.top, row.height)
    }

    /// The byte of line `i` nearest `x` pixels from the box's padding edge: at a character's start, or the
    /// line's end.
    pub fn byte_in_row(&self, i: usize, x: f32) -> usize {
        let (shift, glyphs) = self.glyphs(i);
        let end = self.row_end(i);
        for g in glyphs {
            let c = g.cluster as usize;
            if c >= end {
                break;
            }
            if x < g.x + shift + 0.5 * g.advance {
                return c;
            }
        }
        end.max(self.get(i).start)
    }

    /// Where line `i` ends: before the line break or the space it wrapped at, or at the text's end on the last.
    pub fn row_end(&self, i: usize) -> usize {
        if i + 1 >= self.count() {
            return self.shown.len();
        }
        let (start, next) = (self.get(i).start, self.get(i + 1).start);
        let back = self.shown[..next].char_indices().next_back().map_or(next, |(b, _)| b);
        back.max(start)
    }

    /// Line `i`'s glyphs, and how far to move them right to have them from the box's padding edge; none on the
    /// empty line after a final break.
    fn glyphs(&self, i: usize) -> (f32, &'a [Glyph]) {
        let Some((t, l)) = self.text.and_then(|t| Some((t, t.paragraph.lines.get(i)?))) else {
            return (0.0, &[]);
        };
        let shift = t.rect.x + t.shift(l) - self.origin.0;
        (shift, &t.paragraph.glyphs[l.glyphs.clone()])
    }
}
