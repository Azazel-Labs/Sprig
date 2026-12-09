//! Text selected on the page, outside text fields: a mouse or pen drags over text whose `user-select` is
//! `text` to select it, a double click selects a word and a triple click a whole paragraph, Ctrl+A selects all of
//! it, and Ctrl+C copies it. Each user has their own selection, drawn in their color under the glyphs. The
//! user-agent sheet makes the page unselectable and its text blocks (paragraphs, headings, list items, labels)
//! selectable, as an app wants it; a page changes that with `user-select`.
//!
//! A selection's ends are kept by the element the text flows in and how far into its text they are, so they
//! stay put while the page is laid out again around them.

use sprig_dom::USERS;
use sprig_layout::{LayoutResult, Rect, TextLayout};
use sprig_paint::Highlight;
use sprig_style::Styles;
use sprig_style::computed::{ComputedStyle, UserSelect, Visibility};
use sprig_style::values::Color;

use crate::field::{word_end, word_start};
use crate::find::{FindOptions, occurrences, pick};
use crate::focus::User;
use crate::{Document, NodeId};

#[cfg(test)]
mod tests;

/// Each user's selection color, as their selection in a text field has it.
const COLORS: [u32; USERS as usize] = [
    0x2f6fdf, 0xd93a3a, 0x2e9e4f, 0xd9a400, 0x9b4dd6, 0xe06a1b, 0x1aa3b3, 0xd6458f,
];

/// A place in the page's text: the `nth` text that flows in `owner`, `at` bytes in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TextPoint {
    owner: NodeId,
    nth: u32,
    at: u32,
}

/// One user's selection: where it started and where it's dragged to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Selection {
    anchor: TextPoint,
    focus: TextPoint,
}

/// Every user's selection on the page.
#[derive(Debug, Default)]
pub(crate) struct Selections {
    users: [Option<Selection>; USERS as usize],
    /// Whether a selection changed since the highlights were worked out.
    pub(crate) stale: bool,
}

impl Selections {
    /// Whether anyone has a selection.
    pub(crate) fn any(&self) -> bool {
        self.users.iter().any(Option::is_some)
    }

    fn set(&mut self, user: User, s: Option<Selection>) -> bool {
        let slot = &mut self.users[user.index()];
        if *slot == s {
            return false;
        }
        *slot = s;
        self.stale = true;
        true
    }
}

/// Whether the user can select what's styled `s` and drawn.
fn selectable_style(s: &ComputedStyle) -> bool {
    s.user_select == UserSelect::Text && s.visibility == Visibility::Visible
}

/// Whether the user can select any of text `t`.
fn selectable(styles: &Styles, t: &TextLayout) -> bool {
    t.content
        .run_styles
        .iter()
        .any(|r| styles.get(r.node).is_some_and(selectable_style))
}

/// `at`, moved back to a char boundary of `s` and into it.
fn floor(s: &str, at: u32) -> u32 {
    let mut at = (at as usize).min(s.len());
    while !s.is_char_boundary(at) {
        at -= 1;
    }
    at as u32
}

/// Where point `p` is in `layout`: the text's index and the byte, at a char boundary. `None` when that text
/// is gone.
fn resolve(layout: &LayoutResult, p: TextPoint) -> Option<(usize, u32)> {
    let mut nth = 0;
    for (i, t) in layout.texts.iter().enumerate() {
        if t.owner != p.owner {
            continue;
        }
        if nth == p.nth {
            return Some((i, floor(&t.content.text, p.at)));
        }
        nth += 1;
    }
    None
}

/// Byte `at` of text `i` as a point that stays with the text.
fn point(layout: &LayoutResult, i: usize, at: u32) -> TextPoint {
    let owner = layout.texts[i].owner;
    let nth = layout.texts[..i].iter().filter(|t| t.owner == owner).count() as u32;
    TextPoint { owner, nth, at }
}

/// Where a selection is in `layout`, its first end first; `None` when either end's text is gone.
fn span(layout: &LayoutResult, s: &Selection) -> Option<((usize, u32), (usize, u32))> {
    let (a, b) = (resolve(layout, s.anchor)?, resolve(layout, s.focus)?);
    Some(if b < a { (b, a) } else { (a, b) })
}

/// The selected bytes of each text a selection covers, in order: those of its ends' texts from and to them, and
/// all of those between that the user can select.
fn ranges<'a>(
    layout: &'a LayoutResult,
    styles: &'a Styles,
    s: &Selection,
) -> impl Iterator<Item = (usize, std::ops::Range<u32>)> + 'a {
    let span = span(layout, s);
    let texts = span.map_or(0..0, |(a, b)| a.0..b.0 + 1);
    texts.filter_map(move |i| {
        let ((a, from), (b, to)) = span?;
        let t = &layout.texts[i];
        let from = if i == a { from } else { 0 };
        let to = if i == b { to } else { t.content.text.len() as u32 };
        (from < to && selectable(styles, t)).then_some((i, from..to))
    })
}

/// Works out what the selections highlight in `layout` into `out`, in order of text, and pushes onto `changed`
/// each text whose highlights aren't what they were. Returns whether any changed.
pub(crate) fn highlights(
    sel: &Selections,
    layout: &LayoutResult,
    styles: &Styles,
    out: &mut Vec<Highlight>,
    changed: &mut Vec<usize>,
) -> bool {
    let mut now = Vec::new();
    for (u, s) in sel.users.iter().enumerate() {
        let Some(s) = s else { continue };
        let color = Color::from_hex(COLORS[u]).with_alpha(0.35);
        now.extend(ranges(layout, styles, s).map(|(i, range)| Highlight {
            text: i as u32,
            range,
            color,
        }));
    }
    // In order of text, each text's in order of user.
    now.sort_by_key(|h| h.text);
    if now == *out {
        return false;
    }
    let (mut i, mut j) = (0, 0);
    while i < out.len() || j < now.len() {
        let t = match (out.get(i), now.get(j)) {
            (Some(a), Some(b)) => a.text.min(b.text),
            (Some(a), None) => a.text,
            (None, Some(b)) => b.text,
            (None, None) => break,
        };
        let a = out[i..].iter().take_while(|h| h.text == t).count();
        let b = now[j..].iter().take_while(|h| h.text == t).count();
        if out[i..i + a] != now[j..j + b] {
            changed.push(t as usize);
        }
        i += a;
        j += b;
    }
    *out = now;
    true
}

/// The byte of text `t` nearest `(x, y)`, which is in the text's own coordinates: on the nearest line, the
/// boundary of the glyph nearest `x`, or the line's end past its last.
fn byte_at(t: &TextLayout, x: f32, y: f32) -> u32 {
    let p = &t.paragraph;
    let Some(line) = p.lines.iter().find(|l| y < l.top + l.height).or(p.lines.last()) else {
        return 0;
    };
    let shift = t.shift(line);
    let glyphs = &p.glyphs[line.glyphs.clone()];
    for (k, g) in glyphs.iter().enumerate() {
        if x < g.x + shift + g.advance / 2.0 {
            return g.cluster;
        }
        // The byte after a glyph is the next glyph's (or the line's end).
        if x < g.x + shift + g.advance {
            return glyphs.get(k + 1).map_or(line.range.end as u32, |n| n.cluster);
        }
    }
    let end = line.range.end as u32;
    // A line broken after a space ends before it, as a browser has it.
    let text = &t.content.text;
    let trimmed = text[..(end as usize).min(text.len())]
        .trim_end_matches([' ', '\n'])
        .len() as u32;
    if line.range.start as u32 <= trimmed && end as usize != text.len() {
        trimmed
    } else {
        end
    }
}

/// Whether `(x, y)`, in text `t`'s own coordinates, is over a line of its glyphs.
fn over_glyphs(t: &TextLayout, x: f32, y: f32) -> bool {
    let p = &t.paragraph;
    p.lines.iter().any(|line| {
        let shift = t.shift(line);
        let (x0, x1) = p.glyphs[line.glyphs.clone()]
            .iter()
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), g| {
                (a.min(g.x + shift), b.max(g.x + shift + g.advance))
            });
        (line.top..line.top + line.height).contains(&y) && (x0..x1).contains(&x)
    })
}

impl Document {
    /// Text `t`'s box on the page, scrolled where its scroll containers are, as [`Document::element_rect`] has
    /// boxes.
    fn text_rect(&self, t: &TextLayout) -> Rect {
        let mut rect = t.rect;
        for a in std::iter::once(t.owner).chain(self.tree.ancestors(t.owner)) {
            let (sx, sy) = self.media.scroll_offset(a);
            rect.x -= sx;
            rect.y -= sy;
        }
        rect
    }

    /// The selectable text nearest page point `(x, y)` and the byte in it there: of the texts on the line the
    /// point is on (or else the nearest line), the nearest across. With `within`, only a text in that element.
    fn text_point_at(&self, x: f32, y: f32, within: Option<NodeId>) -> Option<(usize, u32)> {
        let (frame, _) = self.current.as_ref()?;
        let mut best: Option<((f32, f32), usize, Rect)> = None;
        for (i, t) in frame.layout.texts.iter().enumerate() {
            if !selectable(&frame.styles, t) {
                continue;
            }
            if within.is_some_and(|w| t.owner != w && !self.tree.is_inside(t.owner, w)) {
                continue;
            }
            let r = self.text_rect(t);
            let away = |p: f32, start: f32, len: f32| (start - p).max(p - (start + len)).max(0.0);
            let d = (away(y, r.y, r.h), away(x, r.x, r.w));
            // Later texts are drawn over earlier ones: they win a tie.
            if best.is_none_or(|(b, ..)| d <= b) {
                best = Some((d, i, r));
            }
        }
        let (_, i, r) = best?;
        let t = &frame.layout.texts[i];
        Some((i, byte_at(t, x - r.x, y - r.y)))
    }

    /// Starts `user`'s selection at page point `(x, y)`, on the selectable text nearest it in `origin`, what
    /// their pointer went down on: there (`clicks` 1), on the word there (2), or on the whole text (3). Returns
    /// whether it started one: `origin` is selectable.
    pub(crate) fn start_page_selection(&mut self, user: User, origin: NodeId, x: f32, y: f32, clicks: u8) -> bool {
        let selectable = self
            .current
            .as_ref()
            .and_then(|(f, _)| f.styles.get(origin))
            .is_some_and(|s| s.user_select == UserSelect::Text);
        let at = if selectable {
            self.text_point_at(x, y, Some(self.text_scope(origin)))
        } else {
            None
        };
        let Some((i, at)) = at else {
            self.selections.set(user, None);
            return false;
        };
        let (frame, _) = self.current.as_ref().expect("a frame");
        let text = &frame.layout.texts[i].content.text;
        let (from, to) = match clicks {
            1 => (at, at),
            2 => {
                let end = word_end(text, at as usize);
                (word_start(text, end) as u32, end as u32)
            }
            _ => (0, text.len() as u32),
        };
        let s = Selection {
            anchor: point(&frame.layout, i, from),
            focus: point(&frame.layout, i, to),
        };
        self.selections.set(user, Some(s));
        true
    }

    /// The element whose text a press on `node` selects in: the block it's in, the nearest box with text of its
    /// own (or `node`'s own parent chain's top, the page).
    fn text_scope(&self, node: NodeId) -> NodeId {
        let Some((frame, _)) = self.current.as_ref() else {
            return node;
        };
        let owns = |n: NodeId| {
            frame
                .layout
                .texts
                .iter()
                .any(|t| t.owner == n || self.tree.is_inside(t.owner, n))
        };
        std::iter::once(node)
            .chain(self.tree.ancestors(node))
            .find(|&n| frame.layout.box_of(n).is_some() && owns(n))
            .unwrap_or(node)
    }

    /// Drags `user`'s selection's end to the selectable text nearest page point `(x, y)`. Returns whether it
    /// moved.
    pub(crate) fn drag_page_selection(&mut self, user: User, x: f32, y: f32) -> bool {
        let Some(s) = self.selections.users[user.index()] else {
            return false;
        };
        let Some((i, at)) = self.text_point_at(x, y, None) else {
            return false;
        };
        let (frame, _) = self.current.as_ref().expect("a frame");
        let focus = point(&frame.layout, i, at);
        self.selections.set(user, Some(Selection { focus, ..s }))
    }

    /// Selects all the text on the page `user` can select. Returns whether there's any.
    pub(crate) fn select_page(&mut self, user: User) -> bool {
        let Some((frame, _)) = self.current.as_ref() else {
            return false;
        };
        let texts = &frame.layout.texts;
        let first = texts.iter().position(|t| selectable(&frame.styles, t));
        let last = texts.iter().rposition(|t| selectable(&frame.styles, t));
        let (Some(first), Some(last)) = (first, last) else {
            return false;
        };
        let s = Selection {
            anchor: point(&frame.layout, first, 0),
            focus: point(&frame.layout, last, texts[last].content.text.len() as u32),
        };
        self.selections.set(user, Some(s));
        true
    }

    /// The text `user` has selected on the page, outside text fields: what they can select of it, each text
    /// that flows in a block of its own on a line of its own. `None` when they've selected nothing.
    pub fn page_selection(&self, user: User) -> Option<String> {
        let s = self.selections.users[user.index()]?;
        let (frame, _) = self.current.as_ref()?;
        let styles = &frame.styles;
        let mut out = String::new();
        let mut any = false;
        for (i, range) in ranges(&frame.layout, styles, &s) {
            let t = &frame.layout.texts[i];
            if any {
                out.push('\n');
            }
            any = true;
            for run in t.content.runs.iter() {
                let Some(style) = t.content.run_styles.get(run.style as usize) else {
                    continue;
                };
                if !styles.get(style.node).is_some_and(selectable_style) {
                    continue;
                }
                let from = (run.range.start as u32).max(range.start) as usize;
                let to = (run.range.end as u32).min(range.end) as usize;
                if from < to {
                    out.push_str(&t.content.text[from..to]);
                }
            }
        }
        (!out.is_empty()).then_some(out)
    }

    /// Whether `user`'s pointer is over text they can select in `node`, the element it hovers.
    pub(crate) fn over_selectable_text(&self, user: User, node: NodeId) -> bool {
        let (Some((frame, _)), Some((x, y))) = (self.current.as_ref(), self.users[user.index()].pointer) else {
            return false;
        };
        if !frame.styles.get(node).is_some_and(selectable_style) {
            return false;
        }
        // The text an inline element is in flows in the box it's in.
        let Some(owner) = std::iter::once(node)
            .chain(self.tree.ancestors(node))
            .find(|&n| frame.layout.box_of(n).is_some())
        else {
            return false;
        };
        frame.layout.texts.iter().filter(|t| t.owner == owner).any(|t| {
            let r = self.text_rect(t);
            over_glyphs(t, x - r.x, y - r.y)
        })
    }

    /// Whether `user` has a selection on the page, even an empty one (a press on text, not dragged yet).
    pub(crate) fn has_page_selection(&self, user: User) -> bool {
        self.selections.users[user.index()].is_some()
    }

    /// Ends `user`'s drag selecting on the page: a selection of nothing (a click) is taken away. Returns whether
    /// they selected something.
    pub(crate) fn settle_page_selection(&mut self, user: User) -> bool {
        let Some(s) = self.selections.users[user.index()] else {
            return false;
        };
        let empty = self
            .current
            .as_ref()
            .and_then(|(f, _)| span(&f.layout, &s))
            .is_none_or(|(a, b)| a == b);
        if empty {
            self.selections.set(user, None);
        }
        !empty
    }

    /// Selects the next match of `needle` in the text on the page `user` can select, after their selection (before
    /// it, going backwards), going round past the end: see [`Document::find`]. Returns the element it flows in.
    pub(crate) fn find_on_page(&mut self, user: User, needle: &str, options: FindOptions) -> Option<NodeId> {
        let (frame, _) = self.current.as_ref()?;
        let layout = &frame.layout;
        let from = self.selections.users[user.index()]
            .and_then(|s| span(layout, &s))
            .map(|(a, b)| if options.backwards { a } else { b });
        let found = layout
            .texts
            .iter()
            .enumerate()
            .filter(|(_, t)| selectable(&frame.styles, t))
            .flat_map(|(i, t)| {
                occurrences(&t.content.text, needle, options.match_case)
                    .map(move |m| ((i, m.start as u32), (i, m.end as u32)))
            });
        let ((i, start), (_, end)) = pick(found, from, options.backwards)?;
        let s = Selection {
            anchor: point(layout, i, start),
            focus: point(layout, i, end),
        };
        let owner = layout.texts[i].owner;
        self.selections.set(user, Some(s));
        Some(owner)
    }

    /// Takes away `user`'s selection on the page. Returns whether they had one.
    pub fn clear_page_selection(&mut self, user: User) -> bool {
        self.selections.set(user, None)
    }

    /// Copies `user`'s selection on the page to [`Document::copied`]. Returns the element its first text flows in,
    /// or `None` when they've selected nothing.
    pub(crate) fn copy_page_selection(&mut self, user: User) -> Option<NodeId> {
        let text = self.page_selection(user)?;
        let s = self.selections.users[user.index()]?;
        let (frame, _) = self.current.as_ref()?;
        let ((first, _), _) = span(&frame.layout, &s)?;
        let owner = frame.layout.texts[first].owner;
        self.input.copied = text;
        self.send_copied();
        Some(owner)
    }
}
