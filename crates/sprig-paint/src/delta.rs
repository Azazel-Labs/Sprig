//! Handing frames to a renderer on another thread: what changed, copied out of the document's display list, and
//! a copy kept on the renderer's side.
//!
//! The document's thread records a [`FrameDelta`] after each update (the commands the update changed, the fonts
//! the text engine gained) and sends it; the renderer's thread applies it to its [`Mirror`] and uploads what
//! changed. Neither side waits on the other while it works, each costs what changed rather than the page's
//! size, and a pair of deltas sent back and forth reuses its buffers: no allocation once they're grown.

use std::ops::Range;

use sprig_style::transition::Track;
use sprig_style::values::Color;
use sprig_text::{GlyphFont, Glyphs};

use crate::{Cmd, DisplayList, GlyphPos, Splice, scaled_glyph};

/// One frame's change to a display list, copied out with the fonts the text engine gained: what a renderer on
/// another thread needs to bring its [`Mirror`] in step. Deltas must be applied in the order they were
/// recorded, none skipped.
#[derive(Clone, Debug)]
pub struct FrameDelta {
    /// The whole list, not a change to it.
    full: bool,
    /// The list's length in commands.
    len: usize,
    size: (f32, f32),
    canvas: Color,
    time: f64,
    /// The commands that changed, merged and in order: all of them when `full`.
    ranges: Vec<Range<usize>>,
    /// When `spliced`, what was cut and added before those changed (see [`Splice`]): its `changed` is unused.
    spliced: bool,
    edit: Splice,
    /// The added commands' values, then the changed ones', in order.
    cmds: Vec<Cmd>,
    /// The list's glyph count, and the glyphs of the runs among `cmds`, in order.
    glyph_len: usize,
    glyphs: Vec<GlyphPos>,
    tracks: Vec<Track>,
    animated: Vec<(u32, u32)>,
    /// How many fonts the text engine had before `fonts`: the mirror's must have that many.
    fonts_from: usize,
    fonts: Vec<GlyphFont>,
}

impl Default for FrameDelta {
    fn default() -> FrameDelta {
        FrameDelta {
            full: true,
            len: 0,
            size: (0.0, 0.0),
            canvas: Color::TRANSPARENT,
            time: 0.0,
            ranges: Vec::new(),
            spliced: false,
            edit: Splice::default(),
            cmds: Vec::new(),
            glyph_len: 0,
            glyphs: Vec::new(),
            tracks: Vec::new(),
            animated: Vec::new(),
            fonts_from: 0,
            fonts: Vec::new(),
        }
    }
}

impl FrameDelta {
    /// An empty delta, to record into: as it is, a whole empty list.
    pub fn new() -> FrameDelta {
        FrameDelta::default()
    }

    /// Records `list` [`scaled`](DisplayList::scaled) by `scale` (device pixels, as the renderer draws): only
    /// the commands in `changed` (as a patch returns them) when given, the whole list when `None`. `fonts` are
    /// the engine's [`glyph_fonts`](sprig_text::TextEngine::glyph_fonts) and `fonts_sent` how many of them the
    /// last delta took in; a whole list sends them all again. Reuses the delta's buffers.
    pub fn record(
        &mut self,
        list: &DisplayList,
        changed: Option<&[Range<usize>]>,
        scale: f32,
        fonts: &[GlyphFont],
        fonts_sent: &mut usize,
    ) {
        self.spliced = false;
        self.edit.cut.clear();
        self.edit.added.clear();
        self.record_with(list, changed, scale, fonts, fonts_sent);
    }

    /// [`FrameDelta::record`] for a list spliced by `edit`: what it cut, what it added and what it changed.
    pub fn record_splice(
        &mut self,
        list: &DisplayList,
        edit: &Splice,
        scale: f32,
        fonts: &[GlyphFont],
        fonts_sent: &mut usize,
    ) {
        self.spliced = true;
        self.edit.cut.clone_from(&edit.cut);
        self.edit.added.clone_from(&edit.added);
        self.record_with(list, Some(&edit.changed), scale, fonts, fonts_sent);
    }

    fn record_with(
        &mut self,
        list: &DisplayList,
        changed: Option<&[Range<usize>]>,
        scale: f32,
        fonts: &[GlyphFont],
        fonts_sent: &mut usize,
    ) {
        let one = scale == 1.0;
        self.full = changed.is_none();
        self.len = list.cmds.len();
        self.size = (list.size.0 * scale, list.size.1 * scale);
        self.canvas = list.canvas;
        self.time = list.time;
        self.ranges.clear();
        self.cmds.clear();
        self.glyphs.clear();
        self.glyph_len = list.glyphs.len();
        if let Some(changed) = changed {
            self.ranges.extend_from_slice(changed);
            for i in self.edit.added.iter().chain(changed).flat_map(|r| r.clone()) {
                let cmd = &list.cmds[i];
                if let Cmd::Glyphs { glyphs, .. } = cmd {
                    let run = &list.glyphs[glyphs.range()];
                    if one {
                        self.glyphs.extend_from_slice(run);
                    } else {
                        self.glyphs.extend(run.iter().map(|&g| scaled_glyph(g, scale)));
                    }
                }
                self.cmds.push(if one { cmd.clone() } else { cmd.scaled(scale) });
            }
        } else {
            self.ranges.push(0..list.cmds.len());
            if one {
                self.cmds.extend_from_slice(&list.cmds);
                self.glyphs.extend_from_slice(&list.glyphs);
            } else {
                self.cmds.extend(list.cmds.iter().map(|c| c.scaled(scale)));
                self.glyphs.extend(list.glyphs.iter().map(|&g| scaled_glyph(g, scale)));
            }
            *fonts_sent = 0;
        }
        // A transform's pivot and moves are in its commands' pixels, so they scale with them.
        if one {
            self.tracks.clone_from(&list.tracks);
        } else {
            self.tracks.clear();
            self.tracks.extend(list.tracks.iter().map(|t| t.scaled(scale)));
        }
        self.animated.clone_from(&list.animated);
        self.fonts_from = *fonts_sent;
        self.fonts.clear();
        self.fonts.extend_from_slice(&fonts[*fonts_sent..]);
        *fonts_sent = fonts.len();
    }

    /// Whether it's the whole list: the renderer prepares it again rather than patching.
    pub fn is_full(&self) -> bool {
        self.full
    }

    /// What was cut and added, when the list was spliced: a renderer splices it in rather than patching
    /// ([`FrameDelta::ranges`] are what changed after).
    pub fn splice(&self) -> Option<&Splice> {
        (self.spliced && !self.full).then_some(&self.edit)
    }

    /// The commands that changed, merged and in order, as a renderer's patch takes them: none when only the
    /// clock moved (running transitions), so drawing at the new time is all there is to do.
    pub fn ranges(&self) -> &[Range<usize>] {
        &self.ranges
    }

    /// The list's time: what a renderer that only moves the clock sets.
    pub fn time(&self) -> f64 {
        self.time
    }
}

/// A renderer thread's copy of a document's display list, and the glyph outlines its text needs, kept in step
/// by [`FrameDelta`]s.
#[derive(Clone, Debug, Default)]
pub struct Mirror {
    pub list: DisplayList,
    pub glyphs: Glyphs,
}

impl Mirror {
    /// Nothing yet: the first delta must be a whole list.
    pub fn new() -> Mirror {
        Mirror::default()
    }

    /// Brings the copy in step with `delta`: copies what changed.
    ///
    /// # Panics
    ///
    /// If `delta` doesn't follow the last one applied (one was skipped, or the first isn't a whole list): the
    /// copy would be wrong.
    pub fn apply(&mut self, delta: &FrameDelta) {
        let list = &mut self.list;
        if delta.full {
            list.cmds.clone_from(&delta.cmds);
            list.glyphs.clone_from(&delta.glyphs);
        } else {
            let mut cmds = delta.cmds.iter();
            let edit = delta.spliced.then_some(&delta.edit);
            let before = edit.map_or(delta.len, |e| e.len_before(delta.len));
            assert!(
                list.cmds.len() == before && list.glyphs.len() <= delta.glyph_len,
                "a frame delta changes a list of {} commands and {} glyphs, not this one of {} and {}: apply every \
                 delta, in order, starting from a whole list",
                before,
                delta.glyph_len,
                list.cmds.len(),
                list.glyphs.len()
            );
            if let Some(edit) = edit {
                edit.apply(&mut list.cmds, |_| {
                    cmds.next().expect("a command for every one added").clone()
                });
            }
            // A patch or a splice only adds glyphs, after the ones runs it didn't change keep.
            list.glyphs.resize(delta.glyph_len, GlyphPos::default());
            let mut glyphs = delta.glyphs.iter();
            for i in edit.iter().flat_map(|e| &e.added).flat_map(|r| r.clone()) {
                if let Cmd::Glyphs { glyphs: run, .. } = &list.cmds[i] {
                    for k in run.range() {
                        list.glyphs[k] = *glyphs.next().expect("the glyphs of every run");
                    }
                }
            }
            for i in delta.ranges.iter().flat_map(|r| r.clone()) {
                let cmd = cmds.next().expect("a command for every index of the ranges");
                if let Cmd::Glyphs { glyphs: run, .. } = cmd {
                    for k in run.range() {
                        list.glyphs[k] = *glyphs.next().expect("the glyphs of every run");
                    }
                }
                list.cmds[i].clone_from(cmd);
            }
        }
        list.size = delta.size;
        list.canvas = delta.canvas;
        list.time = delta.time;
        list.tracks.clone_from(&delta.tracks);
        list.animated.clone_from(&delta.animated);
        let known = self.glyphs.fonts().len();
        assert!(
            known >= delta.fonts_from,
            "a frame delta adds fonts after {} of them, but these glyphs have {known}: apply every delta, in order",
            delta.fonts_from
        );
        // A whole list sends every font again; the ones these glyphs have stay (fonts are only ever added).
        let new = (known - delta.fonts_from).min(delta.fonts.len());
        self.glyphs.add_fonts(&delta.fonts[new..]);
    }
}
