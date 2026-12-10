//! SVG text: segments, glyphs placed along a line, text anchors, and paint through a `<use>`.

use super::*;

/// What laying out an svg `text` fills, kept between builds.
#[derive(Clone, Debug, Default)]
pub(crate) struct TextScratch {
    /// Its characters, white space collapsed, its segments one after another.
    pub(crate) text: String,
    /// Each segment's runs, their ranges in the segment's text.
    pub(crate) runs: Vec<TextRun>,
    /// For each run style: the element it's from, and whether its font is slanted for an italic.
    pub(crate) styles: Vec<(NodeId, bool)>,
    pub(crate) segments: Vec<TextSegment>,
    pub(crate) glyphs: Vec<PlacedGlyph>,
}

/// Svg text set in one go: the `text` element's, or what follows a `tspan` that moves it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct TextSegment {
    /// Where its text and its runs start.
    pub(crate) text: usize,
    pub(crate) runs: usize,
    /// Its `x` and `y`, where it sets them (and so starts a chunk, which `text-anchor` places), and its `dx` and
    /// `dy`.
    pub(crate) placed: [Option<f32>; 2],
    pub(crate) shift: [f32; 2],
    pub(crate) anchor: TextAnchor,
}

/// A glyph of svg text, its origin on the baseline in user units.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PlacedGlyph {
    pub(crate) font: FontId,
    pub(crate) glyph: u32,
    pub(crate) size: f32,
    /// Its run's style, in [`TextScratch::styles`].
    pub(crate) style: u32,
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) advance: f32,
}

/// Moves a chunk's glyphs (from `first`, set from `x0` to `x1`) by its `text-anchor`.
pub(crate) fn anchor_chunk(glyphs: &mut [PlacedGlyph], (first, x0, anchor): (usize, f32, TextAnchor), x1: f32) {
    let shift = match anchor {
        TextAnchor::Start => return,
        TextAnchor::Middle => 0.5 * (x1 - x0),
        TextAnchor::End => x1 - x0,
    };
    for g in &mut glyphs[first..] {
        g.x -= shift;
    }
}

impl Builder<'_> {
    /// Draws an svg `text`: each run of its glyphs as a glyph run when it's filled with a color in a drawing that's
    /// only moved and scaled, and otherwise (a gradient, a stroke, a turned or skewed drawing) as their outlines,
    /// painted like a shape.
    pub(crate) fn svg_text(
        &mut self,
        root: NodeId,
        node: NodeId,
        t: &Transform,
        opacity: f32,
        basis: [f32; 2],
        via: Option<&Through>,
    ) {
        let Some(bbox) = self.svg_text_layout(node, basis) else {
            return;
        };
        let s = std::mem::take(&mut self.svg_text);
        let styles = self.styles;
        let t = *t;
        let simple = t[1] == 0.0 && t[2] == 0.0 && t[0] == t[3] && t[0] > 0.0;
        let mut i = 0;
        while i < s.glyphs.len() {
            let first = s.glyphs[i];
            let mut j = i + 1;
            while j < s.glyphs.len() {
                let g = &s.glyphs[j];
                if (g.font, g.size, g.style) != (first.font, first.size, first.style) {
                    break;
                }
                j += 1;
            }
            let piece = &s.glyphs[i..j];
            i = j;
            let (element, slanted) = s.styles[first.style as usize];
            let Some(style) = styles.get(element) else { continue };
            if style.visibility != Visibility::Visible {
                continue;
            }
            let (color, mut svg) = paint_through(style, via);
            let skew = if slanted { ITALIC_SKEW } else { 0.0 };
            if simple && svg.stroke == SvgFill::None {
                let alpha = svg.fill_opacity * opacity;
                match self.svg_brush(&svg.fill, color, alpha, root, Some(bbox), &t, basis) {
                    Some(Brush::Solid(c)) => {
                        let k = t[0];
                        let positions = piece.iter().map(|g| GlyphPos {
                            glyph: g.glyph,
                            x: k * g.x + t[4],
                            y: k * g.y + t[5],
                        });
                        // From the page's origin, so drawn text that moves slowly (an animation) moves smoothly.
                        self.push_glyphs(first.font, first.size * k, c, [skew, 0.0], [0.0, 0.0], positions);
                        continue;
                    }
                    None => continue,
                    Some(Brush::Gradient(_)) => {}
                }
            }
            let mut b = PathBuilder::new();
            for g in piece {
                let outline = self.engine.outline(g.font, g.glyph);
                // Em units, y up, to user units.
                let at = |p: [f32; 2]| [g.x + (p[0] + skew * p[1]) * g.size, g.y - p[1] * g.size];
                for contour in outline.iter() {
                    let start = match contour.first() {
                        Some(OutlineSegment::Line(p)) => p[0],
                        Some(OutlineSegment::Quad(p)) => p[0],
                        Some(OutlineSegment::Cubic(p)) => p[0],
                        None => continue,
                    };
                    b.move_to(at(start));
                    for seg in contour {
                        match *seg {
                            OutlineSegment::Line([_, p]) => b.line_to(at(p)),
                            OutlineSegment::Quad([_, c, p]) => b.quad_to(at(c), at(p)),
                            OutlineSegment::Cubic([_, c1, c2, p]) => b.cubic_to(at(c1), at(c2), at(p)),
                        }
                    }
                    b.close();
                }
            }
            // A font's outlines are drawn nonzero, whatever `fill-rule` says.
            if svg.fill_rule != computed::FillRule::NonZero {
                svg.to_mut().fill_rule = computed::FillRule::NonZero;
            }
            self.svg_shape(
                root,
                style,
                Some(Arc::new(b.finish())),
                Some(bbox),
                color,
                &svg,
                &t,
                opacity,
                basis,
            );
        }
        self.svg_text = s;
    }

    /// Lays out the svg `text` at `node` into [`Builder::svg_text`], in its user units, and returns its bounds there:
    /// its glyphs' advances, from their fonts' ascent to their descent. `None` when it has no glyphs.
    pub(crate) fn svg_text_layout(&mut self, node: NodeId, basis: [f32; 2]) -> Option<[f32; 4]> {
        let mut s = std::mem::take(&mut self.svg_text);
        s.text.clear();
        s.runs.clear();
        s.styles.clear();
        s.segments.clear();
        s.glyphs.clear();
        // White space collapses to one space, and none at either end.
        let mut space = true;
        self.svg_text_collect(&mut s, node, basis, &mut space, 0);
        if s.text.ends_with(' ') {
            s.text.pop();
            // The last character is always the last run's.
            if let Some(r) = s.runs.last_mut() {
                r.range.end -= 1;
                if r.range.is_empty() {
                    s.runs.pop();
                }
            }
        }
        let params = ParagraphParams {
            width: None,
            wrap: false,
            break_words: sprig_text::BreakWords::Overflowing,
            align: TextAlign::Start,
            line_height: None,
        };
        let styles = self.styles;
        let mut pen = [0.0f32; 2];
        // The chunk being set: its first glyph, where it starts, and its anchor.
        let mut chunk = (0, 0.0, TextAnchor::Start);
        for k in 0..s.segments.len() {
            let seg = s.segments[k];
            let text_end = s.segments.get(k + 1).map_or(s.text.len(), |n| n.text);
            let runs_end = s.segments.get(k + 1).map_or(s.runs.len(), |n| n.runs);
            let starts_chunk = seg.placed.iter().any(Option::is_some);
            if starts_chunk {
                anchor_chunk(&mut s.glyphs, chunk, pen[0]);
            }
            pen = [
                seg.placed[0].unwrap_or(pen[0]) + seg.shift[0],
                seg.placed[1].unwrap_or(pen[1]) + seg.shift[1],
            ];
            if starts_chunk {
                chunk = (s.glyphs.len(), pen[0], seg.anchor);
            }
            if seg.runs >= runs_end {
                continue;
            }
            let p = self
                .engine
                .layout_shared(&s.text[seg.text..text_end], &s.runs[seg.runs..runs_end], &params);
            let baseline = p.lines.first().map_or(0.0, |l| l.baseline);
            let mut end = 0.0f32;
            for g in &p.glyphs {
                let element = s.styles[g.style as usize].0;
                let dominant = styles
                    .get(element)
                    .map_or(DominantBaseline::Alphabetic, |st| st.svg.dominant_baseline);
                let (ascent, descent, _) = self.engine.metrics(g.font);
                // How far below `y` the baseline goes, in em.
                let drop = match dominant {
                    DominantBaseline::Alphabetic => 0.0,
                    DominantBaseline::Middle => 0.25,
                    DominantBaseline::Central => 0.5 * (ascent - descent),
                    DominantBaseline::Hanging => 0.8 * ascent,
                    DominantBaseline::TextTop => ascent,
                    DominantBaseline::TextBottom => -descent,
                };
                s.glyphs.push(PlacedGlyph {
                    font: g.font,
                    glyph: g.glyph,
                    size: g.size,
                    style: g.style,
                    x: pen[0] + g.x,
                    y: pen[1] + (g.y - baseline) + drop * g.size,
                    advance: g.advance,
                });
                end = end.max(g.x + g.advance);
            }
            pen[0] += end;
        }
        anchor_chunk(&mut s.glyphs, chunk, pen[0]);
        let mut bounds: Option<[f32; 4]> = None;
        for g in &s.glyphs {
            let (ascent, descent, _) = self.engine.metrics(g.font);
            let b = [g.x, g.y - ascent * g.size, g.x + g.advance, g.y + descent * g.size];
            bounds = Some(match bounds {
                Some(o) => [o[0].min(b[0]), o[1].min(b[1]), o[2].max(b[2]), o[3].max(b[3])],
                None => b,
            });
        }
        self.svg_text = s;
        bounds
    }

    /// Adds the text of `node` (the `text`, or a `tspan` in it, `depth` deep) and of its `tspan`s to `s`, in
    /// document order: a `tspan` that moves starts a segment, and each element's text is a run in its own font.
    pub(crate) fn svg_text_collect(
        &mut self,
        s: &mut TextScratch,
        node: NodeId,
        basis: [f32; 2],
        space: &mut bool,
        depth: u32,
    ) {
        let (tree, styles) = (self.tree, self.styles);
        let Some(style) = styles.get(node) else { return };
        if style.display == Display::None || depth > MAX_TSPANS {
            return;
        }
        let (placed, shift) = self
            .svg_parsed(node, basis)
            .map_or(([None; 2], [0.0; 2]), |p| (p.placed, p.shift));
        if depth == 0 || placed.iter().any(Option::is_some) || shift != [0.0; 2] {
            s.segments.push(TextSegment {
                text: s.text.len(),
                runs: s.runs.len(),
                // The text starts a chunk at its `x` and `y`, which are 0 where it doesn't set them.
                placed: if depth == 0 {
                    placed.map(|v| Some(v.unwrap_or(0.0)))
                } else {
                    placed
                },
                shift,
                anchor: style.svg.text_anchor,
            });
        }
        let choice = self.engine.choose(
            &style.font_family,
            style.font_weight,
            style.font_style == FontStyle::Italic,
        );
        let index = s.styles.len() as u32;
        s.styles.push((node, choice.synthetic_italic));
        let tspan = self.atoms.get("tspan");
        for child in tree.children(node) {
            match &tree.node(child).kind {
                NodeKind::Text(text) => {
                    let Some(&seg) = s.segments.last() else { return };
                    let start = s.text.len();
                    // A word goes on across tspans: one capitalized has its first letter before this text.
                    let mut in_word = s
                        .text
                        .chars()
                        .rev()
                        .take_while(|c| !c.is_whitespace())
                        .any(char::is_alphanumeric);
                    for c in text.chars() {
                        if c.is_whitespace() {
                            in_word = false;
                            if !*space {
                                s.text.push(' ');
                                *space = true;
                            }
                        } else {
                            style.text_transform.push(c, &mut in_word, &mut s.text);
                            *space = false;
                        }
                    }
                    let end = s.text.len();
                    if end == start {
                        continue;
                    }
                    let (a, b) = (start - seg.text, end - seg.text);
                    let in_segment = s.runs.len() > seg.runs;
                    match s.runs.last_mut() {
                        Some(r) if in_segment && r.style == index && r.range.end == a => r.range.end = b,
                        _ => s.runs.push(TextRun {
                            range: a..b,
                            font: choice.font,
                            size: style.font_size,
                            style: index,
                            letter_spacing: style.letter_spacing,
                            inline_box: None,
                            vertical_align: sprig_text::VerticalAlign::default(),
                            edges: [0.0; 2],
                        }),
                    }
                }
                NodeKind::Element(e) if Some(e.tag) == tspan => {
                    self.svg_text_collect(s, child, basis, space, depth + 1);
                }
                _ => {}
            }
        }
    }
}

/// What a `use` passes the element it draws: the color and svg paint it inherits from the use, and those it would
/// inherit where it is, to tell what it inherits from what it sets.
pub(crate) struct Through {
    pub(crate) outside_color: Color,
    pub(crate) outside: Arc<SvgPaint>,
    pub(crate) color: Color,
    pub(crate) svg: SvgPaint,
}

/// The color and svg paint `style` draws with: its own, but through a use, each that's what it would inherit where
/// it is comes from the use instead.
pub(crate) fn paint_through<'s>(style: &'s ComputedStyle, via: Option<&Through>) -> (Color, Cow<'s, SvgPaint>) {
    let Some(v) = via else {
        return (style.color, Cow::Borrowed(&*style.svg));
    };
    let color = if style.color == v.outside_color {
        v.color
    } else {
        style.color
    };
    let (own, out, from) = (&*style.svg, &*v.outside, &v.svg);
    macro_rules! pick {
        ($($f:ident),* $(,)?) => {
            SvgPaint { $($f: if own.$f == out.$f { from.$f.clone() } else { own.$f.clone() }),* }
        };
    }
    let svg = pick!(
        fill,
        fill_rule,
        clip_rule,
        fill_opacity,
        stroke,
        stroke_width,
        stroke_linecap,
        stroke_linejoin,
        stroke_miterlimit,
        stroke_opacity,
        stroke_dasharray,
        stroke_dashoffset,
        stop_color,
        stop_opacity,
        text_anchor,
        dominant_baseline,
    );
    (color, Cow::Owned(svg))
}
