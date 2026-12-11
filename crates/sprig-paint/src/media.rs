//! What a page draws from outside its markup: the clock, scroll offsets, offsets set from code, and the tracks that animate commands.

use super::*;

/// How far a host moves a box, as CSS's `translate` property with lengths and percentages: pixels, plus shares of
/// the box's own width and height. Painted alone, with nothing restyled or laid out (see
/// `Document::set_offset`): a slider's fill moved by a percentage of itself, say.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Translate {
    pub x: f32,
    pub y: f32,
    /// Percent of the box's width, added to `x`.
    pub x_percent: f32,
    /// Percent of the box's height, added to `y`.
    pub y_percent: f32,
}

impl Translate {
    /// A move of `x` by `y` pixels.
    pub const fn px(x: f32, y: f32) -> Translate {
        Translate {
            x,
            y,
            x_percent: 0.0,
            y_percent: 0.0,
        }
    }

    /// A move by `x` percent of the box's width and `y` percent of its height.
    pub const fn percent(x: f32, y: f32) -> Translate {
        Translate {
            x: 0.0,
            y: 0.0,
            x_percent: x,
            y_percent: y,
        }
    }

    /// The move in pixels, for a box `w` by `h`.
    #[inline]
    pub fn resolve(self, w: f32, h: f32) -> (f32, f32) {
        (self.x + self.x_percent * w / 100.0, self.y + self.y_percent * h / 100.0)
    }
}

/// What a page draws that isn't in its markup: loaded Lottie animations by their `src`, the time they're
/// drawn at, how far its scroll containers are scrolled, and how far the host moved boxes.
#[derive(Clone, Debug, Default)]
pub struct Media {
    pub animations: FastMap<String, Arc<lottie::Animation>>,
    /// The `lottie` elements whose `src` is loaded, with what they play: what's drawn. Kept up to date with
    /// their attributes and `animations` by whoever changes those.
    pub playing: FastMap<NodeId, Playing>,
    /// The `img` elements whose `src` is loaded, with their image: what's drawn. Kept up to date with their
    /// attributes by whoever loads images.
    pub images: FastMap<NodeId, Sprite>,
    /// Loaded images by the address that names them: what an `img`'s `src` and a `background-image`'s `url()`
    /// name, without a fragment (see [`Media::sprite`]). Backgrounds whose image is missing draw nothing.
    pub sources: FastMap<String, Arc<sprig_image::Image>>,
    /// Seconds since the animations started.
    pub time: f64,
    /// Each scrolled scroll container's offset, `(x, y)`: how far its content is moved left and up. Those
    /// missing aren't scrolled.
    pub scroll: FastMap<NodeId, (f32, f32)>,
    /// How far each scroll container whose content overflows can be scrolled, `(x, y)`: what its scrollbars
    /// show (see [`scrollbars`]). Those missing have none. Kept up to date by whoever lays the page out.
    pub scroll_range: FastMap<NodeId, (f32, f32)>,
    /// Boxes the host moves, by a translate before their `transform` (see [`element_transform`]).
    pub translate: FastMap<NodeId, Translate>,
    /// The running transitions, in order of element and property, one at most for each: the renderers
    /// evaluate them, and paint keeps what they change drawn (a box fading in from `opacity: 0`, a background
    /// fading to transparent) while they run.
    pub tracks: Vec<Track>,
    /// The selected text, drawn under its glyphs, in order of text. Kept up to date with the layout by whoever
    /// keeps the selection.
    pub highlights: Vec<Highlight>,
    /// The effects elements can name with `effect`, registered by the host.
    pub effects: sprig_fx::effect::Effects,
    /// Host input overrides, local to each element. Values are validated against registered parameters.
    pub effect_inputs: FastMap<NodeId, Vec<EffectInput>>,
    /// The running transitions of effects' inputs, in order of element and custom property, one at most for
    /// each: an element's effect is drawn with them (see [`sprig_fx::effect::Call::ramped`]).
    pub ramps: Vec<ParamRamp>,
}

/// A host value that takes precedence over an effect's CSS input and its transition.
#[derive(Clone, Debug, PartialEq)]
pub struct EffectInput {
    pub effect: Arc<str>,
    pub param: Arc<str>,
    pub value: sprig_fx::effect::Value,
}

/// A transition of an effect's input, for one element: the custom property it's read from, the value it's headed
/// to (what the property says now), and how it gets there.
#[derive(Clone, Debug, PartialEq)]
pub struct ParamRamp {
    pub node: NodeId,
    pub property: Arc<str>,
    pub to: sprig_fx::effect::Value,
    pub ramp: sprig_fx::effect::Ramp,
}

/// Text selected on the page: bytes of one of the layout's texts, drawn under in a color. Only the glyphs of
/// elements whose `user-select` is `text` are covered.
#[derive(Clone, Debug, PartialEq)]
pub struct Highlight {
    /// The text, an index into the layout's texts.
    pub text: u32,
    /// The bytes selected.
    pub range: Range<u32>,
    pub color: Color,
}

/// An image, or the region of one that an address's `#xywh=` fragment names: a sprite on a sheet. Drawn, it's as
/// big as its region, and nothing of the image outside it shows (blending doesn't reach past it either).
#[derive(Clone, Debug, PartialEq)]
pub struct Sprite {
    pub image: Arc<sprig_image::Image>,
    /// The region in the image's pixels: x, y, width, height, inside the image and not empty.
    pub region: [u32; 4],
}

impl Sprite {
    /// All of `image`.
    pub fn whole(image: Arc<sprig_image::Image>) -> Sprite {
        let (w, h) = image.size();
        Sprite {
            image,
            region: [0, 0, w, h],
        }
    }

    /// The sprite that `src`'s fragment names in `image`: a media fragment's `xywh=x,y,w,h`, in pixels (or with
    /// `pixel:`) or in percent of the image (with `percent:`), cut to the image. All of it, without a fragment or
    /// with one that doesn't parse; `None` when the region is outside the image.
    pub fn of(image: Arc<sprig_image::Image>, src: &str) -> Option<Sprite> {
        let (w, h) = image.size();
        let whole = Sprite::whole(image);
        match src.split_once('#').and_then(|(_, f)| xywh(f, w, h)) {
            Some(r) => whole.part(r),
            None => Some(whole),
        }
    }

    /// How big it's drawn at its natural size: its region's size.
    #[inline]
    pub fn size(&self) -> (u32, u32) {
        (self.region[2], self.region[3])
    }

    /// Part of it: region `r` (x, y, width, height, from this one's corner) cut to this one; `None` when nothing's
    /// left.
    pub fn part(&self, r: [u32; 4]) -> Option<Sprite> {
        let [x, y, w, h] = self.region;
        let (x0, y0) = (r[0].min(w), r[1].min(h));
        let (x1, y1) = (r[0].saturating_add(r[2]).min(w), r[1].saturating_add(r[3]).min(h));
        (x1 > x0 && y1 > y0).then(|| Sprite {
            image: Arc::clone(&self.image),
            region: [x + x0, y + y0, x1 - x0, y1 - y0],
        })
    }
}

/// A media fragment's `xywh` region in an image `w` by `h`, rounded to pixels, if `fragment` has one that parses.
fn xywh(fragment: &str, w: u32, h: u32) -> Option<[u32; 4]> {
    let value = fragment.split('&').find_map(|p| p.strip_prefix("xywh="))?;
    let (percent, value) = match value.split_once(':') {
        Some(("pixel", v)) => (false, v),
        Some(("percent", v)) => (true, v),
        Some(_) => return None,
        None => (false, value),
    };
    let mut n = [0.0f32; 4];
    let mut parts = value.split(',');
    for v in &mut n {
        *v = parts.next()?.trim().parse().ok()?;
        if !(v.is_finite() && *v >= 0.0) {
            return None;
        }
    }
    if parts.next().is_some() {
        return None;
    }
    if percent {
        for (v, s) in n.iter_mut().zip([w, h, w, h]) {
            *v *= s as f32 / 100.0;
        }
    }
    Some(n.map(|v| v.round() as u32))
}

/// What a `lottie` element plays: its animation, and whether it loops (its `loop` attribute isn't `false`).
#[derive(Clone, Debug)]
pub struct Playing {
    pub animation: Arc<lottie::Animation>,
    pub looping: bool,
}

impl Media {
    /// A host override for one parameter, if present.
    pub fn effect_input(&self, node: NodeId, effect: &str, param: &str) -> Option<sprig_fx::effect::Value> {
        self.effect_inputs
            .get(&node)?
            .iter()
            .find(|v| &*v.effect == effect && &*v.param == param)
            .map(|v| v.value)
    }

    /// The sprite an address names: a loaded image's whole, or with a `#xywh=` fragment, the region of the image
    /// its address before the `#` names (an image loaded under the whole address, `#` and all, comes first).
    pub fn sprite(&self, src: &str) -> Option<Sprite> {
        if let Some(image) = self.sources.get(src) {
            return Some(Sprite::whole(Arc::clone(image)));
        }
        let (base, _) = src.split_once('#')?;
        Sprite::of(Arc::clone(self.sources.get(base)?), src)
    }

    /// How far a scroll container is scrolled.
    #[inline]
    pub fn scroll_offset(&self, node: NodeId) -> (f32, f32) {
        self.scroll.get(&node).copied().unwrap_or_default()
    }

    /// How far the host moved a box `w` by `h`, in pixels, if it did.
    #[inline]
    pub fn translate(&self, node: NodeId, w: f32, h: f32) -> Option<(f32, f32)> {
        self.translate.get(&node).map(|t| t.resolve(w, h))
    }

    /// Whether the host moves a box.
    #[inline]
    pub fn translated(&self, node: NodeId) -> bool {
        self.translate.contains_key(&node)
    }

    /// Where `node`'s transition of `p` is in `tracks`, if it has one running.
    #[inline]
    pub fn track(&self, node: NodeId, p: Animatable) -> Option<usize> {
        if self.tracks.is_empty() {
            return None;
        }
        self.tracks
            .binary_search_by(|t| (t.node, t.property).cmp(&(node, p)))
            .ok()
    }

    /// Where `node`'s transition of custom property `property` is in `ramps`, if it has one running.
    #[inline]
    pub fn ramp(&self, node: NodeId, property: &str) -> Option<usize> {
        if self.ramps.is_empty() {
            return None;
        }
        self.ramps
            .binary_search_by(|r| (r.node, &*r.property).cmp(&(node, property)))
            .ok()
    }

    /// Whether `node` has a transition running.
    #[inline]
    pub fn animates(&self, node: NodeId) -> bool {
        !self.tracks.is_empty() && {
            let at = self.tracks.partition_point(|t| t.node < node);
            self.tracks.get(at).is_some_and(|t| t.node == node)
        }
    }

    /// Whether `node`'s opacity is transitioning: it's then painted, in a layer, whatever its opacity is.
    #[inline]
    pub(crate) fn fades(&self, node: NodeId) -> bool {
        self.track(node, Animatable::Opacity).is_some()
    }

    /// Whether `node`'s transform is transitioning: it's then drawn through a transform, even at `none`.
    #[inline]
    pub(crate) fn moves(&self, node: NodeId) -> bool {
        self.track(node, Animatable::Transform).is_some()
    }

    /// The transition of `color` the text styled by `node` follows: `node`'s own, or that of the nearest
    /// element it inherits its color from (through elements that don't set theirs).
    pub(crate) fn color_track(&self, tree: &Tree, styles: &Styles, mut node: NodeId) -> Option<usize> {
        if !self.tracks.iter().any(|t| t.property == Animatable::Color) {
            return None;
        }
        loop {
            if let Some(k) = self.track(node, Animatable::Color) {
                return Some(k);
            }
            if styles.get(node)?.color_set {
                return None;
            }
            node = tree.node(node).parent()?;
        }
    }
}

/// `cmd` as transition `track` draws it at `time`: its color, opacity or transform the track's value then.
pub fn animated(cmd: &Cmd, track: &Track, time: f64) -> Cmd {
    use sprig_style::transition::AnimatedValue as V;
    let mut c = cmd.clone();
    match (&mut c, track.at(time)) {
        (
            Cmd::Fill {
                paint: Paint::Solid(color),
                ..
            }
            | Cmd::Glyphs { color, .. },
            V::Colors(v),
        ) => *color = v[0],
        (Cmd::Border { colors, .. }, V::Colors(v)) => *colors = Rgba8::pack4(v),
        (Cmd::PushLayer { opacity } | Cmd::PushOpacity { opacity }, V::Opacity(o)) => *opacity = o,
        (Cmd::PushTransform(m), V::Transform(v)) => *m = track.pivoted(&v.matrix()),
        _ => {}
    }
    c
}

/// Ties the running transitions of `media` to the commands they change ([`DisplayList::animated`]), after a
/// build or a patch, adding to `changed` each command whose tie changed (a renderer uploads it again).
#[allow(clippy::too_many_arguments)]
pub(crate) fn attach_tracks(
    list: &mut DisplayList,
    index: &PaintIndex,
    tree: &Tree,
    styles: &Styles,
    layout: &LayoutResult,
    viewport: (f32, f32),
    media: &Media,
    changed: &mut Vec<usize>,
) {
    list.time = media.time;
    if media.tracks.is_empty() && list.animated.is_empty() {
        list.tracks.clear();
        return;
    }
    list.tracks.clone_from(&media.tracks);
    let mut now: Vec<(u32, u32)> = Vec::with_capacity(list.animated.len());
    let mut pinned = Vec::new();
    let cmds = &list.cmds;
    let tie = |now: &mut Vec<(u32, u32)>, c: usize, k: usize| now.push((cmd_index(c), k as u32));
    let texts_of = |node: NodeId| {
        let at = index.node_texts.partition_point(|&(n, _)| n < node);
        index.node_texts[at..]
            .iter()
            .take_while(move |&&(n, _)| n == node)
            .map(|&(_, t)| t as usize)
    };
    for (k, t) in media.tracks.iter().enumerate() {
        if t.property == Animatable::Color {
            continue;
        }
        let Some(style) = styles.get(t.node) else { continue };
        let bc = layout
            .box_index(t.node)
            .and_then(|i| index.boxes.get(i))
            .filter(|bc| bc.is_painted());
        if t.property == Animatable::Opacity {
            if let Some(l) = bc.and_then(|bc| bc.layer()) {
                tie(&mut now, l, k);
            }
            continue;
        }
        // A transform's command turns about the box's origin, where the box is drawn.
        if t.property == Animatable::Transform {
            if let (Some(i), Some(at)) = (layout.box_index(t.node), bc.and_then(|bc| bc.transform())) {
                let o = PaintIndex::origin(layout, index.boxes[i].space);
                let r = layout.boxes[i].rect;
                let rect = Rect::new(r.x - o.0, r.y - o.1, r.w, r.h);
                let ctx = style.length_ctx(styles.root, viewport);
                list.tracks[k].pivot = transform_pivot(style, rect, &ctx, media.translate(t.node, rect.w, rect.h));
                // What a renderer can't move by rewriting the transform alone is drawn at the value now, and
                // painted again each time the clock moves (see `Document::set_time`).
                if pins_transform(cmds, at) {
                    if let Some(m) = list.tracks[k].transform_at(media.time) {
                        pinned.push((at, m));
                    }
                } else {
                    tie(&mut now, at, k);
                }
            }
            continue;
        }
        // A box's background and border are with its shadows; an inline element's, with its text.
        let ranges = bc
            .map(|bc| bc.decor.range())
            .into_iter()
            .chain(texts_of(t.node).filter_map(|i| index.text_cmds(i)));
        for r in ranges {
            for c in r {
                match (&cmds[c], t.property) {
                    (
                        Cmd::Fill {
                            paint: Paint::Solid(color),
                            ..
                        },
                        Animatable::BackgroundColor,
                    ) if *color == style.background_color.resolve(style.color) => {
                        tie(&mut now, c, k);
                        break;
                    }
                    (Cmd::Border { .. }, Animatable::BorderColor) if plain_border(style) => tie(&mut now, c, k),
                    _ => {}
                }
            }
        }
    }
    if media.tracks.iter().any(|t| t.property == Animatable::Color) {
        for &(node, text) in &index.node_texts {
            let Some(k) = media.color_track(tree, styles, node) else {
                continue;
            };
            let (Some(range), Some(style)) = (index.text_cmds(text as usize), styles.get(node)) else {
                continue;
            };
            let glyph_cmds = || range.clone().filter(|&c| matches!(cmds[c], Cmd::Glyphs { .. }));
            // The text's glyph runs are its drawn runs, in order, unless a shadow added runs of its own; then
            // they're told by color, as are the lines through the text.
            let runs = index
                .run_ranges
                .get(text as usize)
                .filter(|r| **r != STALE_RUNS)
                .map(|r| &index.text_runs[r.start as usize..r.end as usize]);
            let drawn = |run: &&TextRun| matches!(run, TextRun::Glyphs { drawn: true, .. });
            match runs.filter(|runs| runs.iter().filter(drawn).count() == glyph_cmds().count()) {
                Some(runs) => {
                    for (c, run) in glyph_cmds().zip(runs.iter().filter(drawn)) {
                        if matches!(run, TextRun::Glyphs { node: n, .. } if *n == node) {
                            tie(&mut now, c, k);
                        }
                    }
                }
                None => {
                    for c in glyph_cmds() {
                        if matches!(cmds[c], Cmd::Glyphs { color, blur, .. } if color == style.color && blur == 0.0) {
                            tie(&mut now, c, k);
                        }
                    }
                }
            }
            for c in range.clone() {
                if matches!(&cmds[c], Cmd::Fill { paint: Paint::Solid(color), .. } if *color == style.color)
                    && style.decorations != Default::default()
                {
                    tie(&mut now, c, k);
                }
            }
        }
    }
    for (at, m) in pinned {
        if !matches!(&list.cmds[at], Cmd::PushTransform(t) if *t == m) {
            list.cmds[at] = Cmd::PushTransform(m);
            changed.push(at);
        }
    }
    now.sort_unstable();
    now.dedup_by_key(|e| e.0);
    // The commands whose tie changed, from the two lists in order.
    let (old, mut i, mut j) = (&list.animated, 0, 0);
    while i < old.len() || j < now.len() {
        match (old.get(i), now.get(j)) {
            (Some(a), Some(b)) if a.0 == b.0 => {
                if a.1 != b.1 {
                    changed.push(a.0 as usize);
                }
                i += 1;
                j += 1;
            }
            (Some(a), b) if b.is_none_or(|b| a.0 < b.0) => {
                changed.push(a.0 as usize);
                i += 1;
            }
            (_, Some(b)) => {
                changed.push(b.0 as usize);
                j += 1;
            }
            _ => break,
        }
    }
    list.animated = now;
}
