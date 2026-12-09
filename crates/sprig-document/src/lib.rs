//! Sprig, a fast UI system styled with HTML and CSS conventions, built for agents to write.
//!
//! A [`Document`] holds a parsed page, its style sheets and fonts. [`Document::frame`] runs the pipeline,
//! cascade then layout then paint, and returns a [`Frame`]: the computed styles, the boxes and the display
//! list. Every problem along the way is a [`Diagnostic`] with a code, a source span and usually a fix.
//!
//! A live page keeps its frame. Changes go through the document ([`Document::set_class`],
//! [`Document::set_state`], [`Document::set_attr`], [`Document::set_text`]) and [`Document::update`] brings
//! the frame up to date doing only the work they need: it restyles the elements a change can reach, skips
//! layout when no geometry changed, patches the display list in place, and returns the [`Damage`] a renderer
//! needs to know about.
//!
//! `lottie` elements play Lottie animations by the document's clock: [`Document::set_animation`] (or
//! [`Document::open`]) loads them, [`Document::set_time`] moves the clock, and [`Document::update`] repaints
//! what moved, as for any other change.
//!
//! `img` elements show images: [`Document::load_image`] (or [`Document::set_image`], or [`Document::open`], which
//! reads them from beside the page) loads what a `src` names, in any format [`sprig_image`] reads (PNG, QOI, BMP,
//! TGA, and DDS or KTX2 with or without BC1 to BC7 blocks), and the next update lays out and repaints the
//! elements that show it. A `background-image: url()` names an image the same way.
//!
//! A list too long to keep a row for every item is a [`VirtualList`]: a screenful of rows in a scroll container,
//! reused as it scrolls.
//!
//! ```
//! use sprig_document::{Document, Viewport};
//!
//! let mut doc = Document::from_html("page.html", r#"<body><p style="color: teal">Hello</p></body>"#);
//! assert!(doc.diagnostics().is_empty());
//! let frame = doc.frame(Viewport { width: 320.0, height: 200.0, auto_height: false });
//! let image = doc.render(&frame, 1.0);
//! assert_eq!((image.width, image.height), (320, 200));
//! ```

use std::fmt::Write as _;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub use density::{DensitySource, InputDistances, ScreenDensity, edid_size_mm};
pub use drag::{Drag, DragData, DragItem, DragKind, DragSource};
pub use edit::{EditError, Template};
pub use events::{AnimationEvent, AnimationEventKind, Event, EventCursor, EventKind};
pub use field::{KeyboardMode, Selection};
pub use focus::{FocusFrom, Key, KeyOutcome, User};
pub use input::{
    Button, Clipboard, FieldKind, Gesture, Input, KeyEvent, Modifiers, PadAxis, PadButton, Pointer, PointerKind,
    Response, TextInput,
};
pub use sprig_dom::{Diagnostic, ElementState, NodeId, Severity, SourceId, Sources, Span};
pub use sprig_jobs::{Jobs, Pool, Serial};
pub use sprig_layout::{BoxLayout, Item, LayoutResult, Layouter, Rect, Viewport};
pub use sprig_paint::cpu::Image;
pub use sprig_paint::sprig_image;
pub use sprig_paint::{Cmd, DisplayList, FrameDelta, Mirror, RRect, Splice, Translate};
pub use sprig_style::{ComputedStyle, Styles, spec_json};
pub use sprig_text::{FaceInfo, GlyphSource, Glyphs, TextEngine};
pub use virtual_list::{Row, VirtualList, VirtualListError};

mod animate;
mod density;
mod drag;
mod edit;
mod events;
mod extent;
mod field;
mod focus;
mod input;
mod select;
mod virtual_list;

use extent::Extent;
use sprig_dom::{Atom, Atoms, Attr, NodeKind, StyleLink, Tree, diag, json};
use sprig_hash::FastMap;
use sprig_paint::lottie::Animation;
use sprig_paint::{Media, PaintIndex, ParamRamp, Playing};
use sprig_style::computed::{PointerEvents, Visibility};
use sprig_style::props::Decl;
use sprig_style::transition::{Animatable, AnimatedValue, AnimatedValues, Ops, Track, transform_pair};
use sprig_style::values::BgImage;
use sprig_style::{CascadeInput, Feature, Origin, RestyleRoot, RuleIndex, StyleSheet, USER_AGENT_CSS, parse_sheet};

/// A style sheet's name and the diagnostics parsing it produced.
struct SheetInfo {
    name: String,
    diagnostics: Vec<Diagnostic>,
}

/// A page: markup, style sheets and fonts.
pub struct Document {
    sources: Sources,
    atoms: Atoms,
    tree: Tree,
    page: SourceId,
    parse_diagnostics: Vec<Diagnostic>,
    /// The user-agent sheet first, then the page's own `<style>` blocks, then linked and added sheets.
    sheets: Vec<StyleSheet>,
    /// Parallel to `sheets`.
    sheet_info: Vec<SheetInfo>,
    index: Option<RuleIndex>,
    engine: TextEngine,
    /// How many of the engine's fonts the last [`Document::record_delta`] passed on.
    fonts_sent: usize,
    /// Linked style sheets not loaded yet (see [`Document::load_links`]).
    pending_links: Vec<StyleLink>,
    linked: Vec<PathBuf>,
    /// The live frame [`Document::update`] keeps up to date, and where its display list's commands came from.
    current: Option<(Frame, PaintIndex)>,
    /// Where to restyle from at the next update.
    restyle: Vec<RestyleRoot>,
    /// Where each of `restyle`'s nodes is in it, so marking a node again is a lookup, not a search.
    restyle_at: FastMap<NodeId, u32>,
    /// Text nodes whose text changed since the last update.
    texts_changed: Vec<NodeId>,
    /// Svg and lottie elements whose drawing changed with an attribute, an animation or the clock.
    svgs_changed: Vec<NodeId>,
    /// Scroll containers scrolled since the last update.
    scrolled: Vec<NodeId>,
    /// Elements moved by [`Document::set_translate`] since the last update.
    translated: Vec<NodeId>,
    /// Boxes to paint again whole with nothing else about them changed: those whose background image was set or
    /// removed since the last update.
    repainted: Vec<NodeId>,
    /// How far each scroll container asked about can scroll in the live frame's layout (see
    /// [`Document::scroll_range`]), until it's laid out again.
    scroll_ranges: Vec<(NodeId, (f32, f32))>,
    /// What each scroll container's content reaches in the live frame's layout, kept to take in a layout
    /// changed in place, and for their scrollbars.
    extents: Vec<Extent>,
    /// Whether `extents` may not hold every scroll container: they're found again at the next layout.
    extents_stale: bool,
    /// Loaded animations, the clock, and the scroll offsets.
    media: Media,
    /// The `lottie` elements, found again whenever nodes are added.
    lotties: Vec<NodeId>,
    /// The `img` elements, found again whenever nodes are added.
    imgs: Vec<NodeId>,
    /// Whether the tree has an `svg` element, found again whenever nodes are added: without one, a text that
    /// changes is never part of a drawing, and [`Document::set_text`] needn't look for one above it.
    has_svg: bool,
    /// Whether the tree changed since the last update in a way that runs the whole pipeline.
    restructured: bool,
    /// The structure edits since the last update, which it takes in place.
    splices: edit::Splices,
    /// The `src` and `loop` attributes' names.
    lottie_attrs: [Atom; 2],
    /// The live frame's layout tree, kept to update in place.
    layouter: Layouter,
    /// An update's lists, kept for the next.
    work: UpdateWork,
    /// What an attribute change restyles for, kept for the next.
    features: Vec<Feature>,
    /// Each user's pointer and focus.
    users: focus::Users,
    /// The text fields, and each user's editing and on-screen keyboard.
    fields: field::Fields,
    /// Each user's pointers, gamepad and the rest of their input.
    input: input::InputState,
    /// What input did, while it's logged.
    events: events::EventLog,
    /// Drags going on, and what was dropped: see [`Document::drag`].
    drags: drag::Drags,
    density: density::Density,
    /// The keyframe animations' state between updates.
    animating: animate::Animating,
    /// Each user's selection on the page, outside text fields.
    selections: select::Selections,
    /// The system's clipboard, when the host plugged it in.
    clipboard: Option<Box<dyn Clipboard>>,
}

/// The lists an update fills, emptied after it so the next one reuses their memory: the changes it takes in
/// (swapped with the document's), the nodes layout has to take in, the nodes and texts paint has to redo.
#[derive(Default)]
struct UpdateWork {
    roots: Vec<RestyleRoot>,
    texts_changed: Vec<NodeId>,
    svgs_changed: Vec<NodeId>,
    scrolled: Vec<NodeId>,
    translated: Vec<NodeId>,
    repainted: Vec<NodeId>,
    moved: Vec<NodeId>,
    nodes: Vec<NodeId>,
    texts: Vec<usize>,
    changes: Vec<sprig_style::StyleChange>,
    /// For [`svg_roots`].
    path: Vec<(NodeId, Option<NodeId>)>,
}

impl UpdateWork {
    fn clear(&mut self) {
        self.changes.clear();
        self.roots.clear();
        self.texts_changed.clear();
        self.svgs_changed.clear();
        self.scrolled.clear();
        self.translated.clear();
        self.repainted.clear();
        self.moved.clear();
        self.nodes.clear();
        self.texts.clear();
    }
}

/// Whether a tree has an `svg` element.
fn has_svg(tree: &Tree, atoms: &Atoms) -> bool {
    atoms.svg().is_some_and(|svg| {
        tree.descendants(tree.root())
            .any(|n| tree.element(n).is_some_and(|e| e.tag == svg))
    })
}

/// The `lottie` elements in a tree.
fn find_lotties(tree: &Tree, atoms: &Atoms) -> Vec<NodeId> {
    find_tagged(tree, atoms, "lottie")
}

/// The elements with tag `name`, in tree order.
fn find_tagged(tree: &Tree, atoms: &Atoms, name: &str) -> Vec<NodeId> {
    let Some(tag) = atoms.get(name) else {
        return Vec::new();
    };
    tree.descendants(tree.root())
        .filter(|&n| tree.element(n).is_some_and(|e| e.tag == tag))
        .collect()
}

/// An image's natural size in CSS pixels: a pixel of it to a pixel.
fn natural_size(image: &sprig_image::Image) -> (f32, f32) {
    (image.width() as f32, image.height() as f32)
}

/// [`Document::scroll_range`] in a layout.
fn scroll_range_in(styles: &Styles, layout: &LayoutResult, node: NodeId) -> Option<(f32, f32)> {
    Extent::new(node).measure(styles, layout, false)
}

/// Measures how far every scroll container scrolls in a new layout, for its scrollbars (`media.scroll_range`),
/// and keeps each scroll offset in `media` within its range: content that shrank scrolls back with it, and a box
/// that's no longer a scroll container isn't scrolled. Each container whose offset or range changes goes in
/// `moved`, to repaint. The ranges it finds go in `ranges`, kept until the next layout, and what each container's
/// content reaches in `extents`, one for every scroll container. With `rescan`, the scroll containers are found
/// again in the layout; without, they're those in `extents`. With `in_place`, the layout is the last one changed
/// in place: the boxes in `moved` from that index on and the texts given were laid out again, and nothing was
/// restyled, so `extents` takes in only those.
#[allow(clippy::too_many_arguments)]
fn clamp_scrolls(
    styles: &Styles,
    layout: &LayoutResult,
    media: &mut Media,
    moved: &mut Vec<NodeId>,
    ranges: &mut Vec<(NodeId, (f32, f32))>,
    extents: &mut Vec<Extent>,
    rescan: bool,
    in_place: Option<(usize, &[usize])>,
) {
    let end = moved.len();
    if rescan {
        let scrolls = |node: NodeId| styles.get(node).is_some_and(sprig_paint::scrolls);
        extents.retain(|e| layout.box_index(e.node).is_some() && scrolls(e.node));
        for b in &layout.boxes {
            if scrolls(b.node) && !extents.iter().any(|e| e.node == b.node) {
                extents.push(Extent::new(b.node));
            }
        }
    }
    media.scroll.retain(|node, _| extents.iter().any(|e| e.node == *node));
    media
        .scroll_range
        .retain(|node, _| extents.iter().any(|e| e.node == *node));
    for e in extents.iter_mut() {
        let node = e.node;
        let range = in_place
            .and_then(|(from, texts)| e.update(styles, layout, &moved[from..end], texts))
            .or_else(|| e.measure(styles, layout, true));
        if let Some(r) = range {
            ranges.push((node, r));
        }
        // Its scrollbars show where it overflows.
        let shown = range.filter(|&(w, h)| w > 0.0 || h > 0.0);
        let resized = match shown {
            Some(r) => media.scroll_range.insert(node, r) != Some(r),
            None => media.scroll_range.remove(&node).is_some(),
        };
        let offset = media.scroll_offset(node);
        let to = range.map_or((0.0, 0.0), |(w, h)| (offset.0.clamp(0.0, w), offset.1.clamp(0.0, h)));
        if to != offset {
            if to == (0.0, 0.0) {
                media.scroll.remove(&node);
            } else {
                media.scroll.insert(node, to);
            }
        }
        if to != offset || resized {
            moved.push(node);
        }
    }
}

/// What changed in the display list at an [`Document::update`], for a renderer to redraw.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Damage {
    /// Nothing: the last frame is still right.
    None,
    /// Only these commands changed, in place; the list kept its length and every other command (the canvas
    /// color may have changed too). A range can take in a few unchanged transform commands between two that
    /// changed (the end of one group and the start of the next), to join them.
    Paint(Vec<Range<usize>>),
    /// Commands were taken out of the list and others put in (a scroll container's children sliding into and out
    /// of view), and some changed in place: a renderer that kept the list before draws only what was added (see
    /// [`Splice`]). Drawn as [`Damage::Full`] is, it's right too.
    Splice(Splice),
    /// The whole list is new.
    Full,
}

/// One run of the pipeline.
#[derive(Clone, Debug)]
pub struct Frame {
    pub viewport: Viewport,
    pub styles: Styles,
    pub layout: LayoutResult,
    pub display_list: DisplayList,
    /// Problems found while computing styles (such as undefined custom properties).
    pub diagnostics: Vec<Diagnostic>,
}

impl Default for Document {
    fn default() -> Document {
        Document::new()
    }
}

impl Document {
    /// An empty page: an `<html>` with an empty `<body>` ([`Document::body`]), for an app that builds all its UI
    /// from code, such as an immediate-mode one, with no markup to start from.
    pub fn new() -> Document {
        Document::from_html("untitled", "<html><body></body></html>")
    }

    /// Parses a page. `name` is what diagnostics call it.
    pub fn from_html(name: &str, html: &str) -> Document {
        let mut sources = Sources::default();
        let mut atoms = Atoms::default();
        let ua_source = sources.add("<user-agent>", USER_AGENT_CSS);
        let mut ua_diags = Vec::new();
        let ua = parse_sheet(
            USER_AGENT_CSS,
            ua_source,
            0,
            Origin::UserAgent,
            &mut atoms,
            &mut ua_diags,
        );
        debug_assert!(ua_diags.is_empty(), "{ua_diags:?}");

        let page = sources.add(name, html);
        let markup = sprig_dom::parse(page, html, &mut atoms);
        let mut sheets = vec![ua];
        let mut sheet_info = vec![SheetInfo {
            name: "<user-agent>".into(),
            diagnostics: Vec::new(),
        }];
        for (i, block) in markup.style_blocks.iter().enumerate() {
            let mut diagnostics = Vec::new();
            let sheet = parse_sheet(
                &block.text,
                page,
                block.offset,
                Origin::Author,
                &mut atoms,
                &mut diagnostics,
            );
            sheets.push(sheet);
            sheet_info.push(SheetInfo {
                name: format!("{name}#style{i}"),
                diagnostics,
            });
        }
        // Searched for only when the page has their tags.
        let read_lottie = atoms.get("lottie").is_some_and(|tag| markup.read_tag(tag));
        let read_svg = atoms.svg().is_some_and(|tag| markup.read_tag(tag));
        let read_img = atoms.get("img").is_some_and(|tag| markup.read_tag(tag));
        let tree = markup.tree;
        let lotties = if read_lottie {
            find_lotties(&tree, &atoms)
        } else {
            Vec::new()
        };
        let has_svg = read_svg && has_svg(&tree, &atoms);
        let imgs = if read_img {
            find_tagged(&tree, &atoms, "img")
        } else {
            Vec::new()
        };
        let lottie_attrs = [atoms.intern("src"), atoms.intern("loop")];
        let mut doc = Document {
            sources,
            atoms,
            tree,
            page,
            parse_diagnostics: markup.diagnostics,
            sheets,
            sheet_info,
            index: None,
            engine: TextEngine::new(),
            fonts_sent: 0,
            pending_links: markup.style_links,
            linked: Vec::new(),
            current: None,
            restyle: Vec::new(),
            restyle_at: FastMap::default(),
            texts_changed: Vec::new(),
            svgs_changed: Vec::new(),
            scrolled: Vec::new(),
            translated: Vec::new(),
            repainted: Vec::new(),
            scroll_ranges: Vec::new(),
            extents: Vec::new(),
            extents_stale: true,
            work: UpdateWork::default(),
            features: Vec::new(),
            media: Media::default(),
            lotties,
            imgs,
            has_svg,
            restructured: false,
            splices: Default::default(),
            lottie_attrs,
            layouter: Layouter::default(),
            users: Default::default(),
            fields: Default::default(),
            input: Default::default(),
            events: Default::default(),
            drags: Default::default(),
            density: Default::default(),
            animating: Default::default(),
            selections: Default::default(),
            clipboard: None,
        };
        doc.find_fields(doc.tree.root(), true);
        doc
    }

    /// Reads a page from disk, with the style sheets it links to (relative to the page).
    pub fn open(path: impl AsRef<Path>) -> std::io::Result<Document> {
        let path = path.as_ref();
        let html = std::fs::read_to_string(path)?;
        let mut doc = Document::from_html(&path.display().to_string(), &html);
        let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
        doc.load_links(&dir);
        doc.load_animations(&dir);
        doc.load_images(&dir);
        Ok(doc)
    }

    /// Loads the animations of `lottie` elements whose `src` isn't loaded yet, relative to `dir`, reporting the
    /// ones that can't be read.
    pub fn load_animations(&mut self, dir: &Path) {
        let mut linked = Vec::new();
        self.load_animations_with(|src| {
            let file = dir.join(src);
            let json = std::fs::read_to_string(&file).map_err(|e| e.to_string());
            linked.push(file);
            json
        });
        self.linked.extend(linked);
    }

    /// Loads the animations of `lottie` elements whose `src` isn't loaded yet, as [`Document::load_animations`]
    /// does, from `read`, which returns an animation's JSON from its `src` or why it can't: for a host that
    /// keeps its files somewhere other than a directory.
    pub fn load_animations_with(&mut self, mut read: impl FnMut(&str) -> Result<String, String>) {
        let mut srcs: Vec<(String, Span)> = Vec::new();
        for n in self.lotties() {
            if let Some(src) = self.attr(n, "src")
                && !self.media.animations.contains_key(src)
                && !srcs.iter().any(|(s, _)| s == src)
            {
                srcs.push((src.to_string(), self.tree.node(n).span));
            }
        }
        for (src, span) in srcs {
            let result = read(&src).and_then(|json| self.set_animation(&src, &json));
            match result {
                Ok(warnings) => self.parse_diagnostics.extend(warnings.iter().map(|w| {
                    Diagnostic::warning(
                        "lottie-unsupported",
                        self.page,
                        span,
                        format!("the animation `{src}` uses what Sprig doesn't draw: {w}"),
                    )
                })),
                Err(e) => self.parse_diagnostics.push(Diagnostic::error(
                    "missing-animation",
                    self.page,
                    span,
                    format!("can't load the animation `{src}`: {e}"),
                )),
            }
        }
    }

    /// Loads (or replaces) the Lottie animation that `lottie` elements with `src` play, from its JSON. Returns
    /// what the file uses that isn't drawn.
    pub fn set_animation(&mut self, src: &str, json: &str) -> Result<Vec<String>, String> {
        let anim = Animation::parse(json)?;
        let warnings = anim.warnings.clone();
        self.media.animations.insert(src.to_string(), Arc::new(anim));
        let nodes: Vec<NodeId> = self.lotties().filter(|&n| self.attr(n, "src") == Some(src)).collect();
        self.svgs_changed.extend(nodes);
        self.find_playing();
        Ok(warnings)
    }

    /// Loads the images that `img` elements' `src` and `background-image`'s `url()` name and that aren't loaded
    /// yet, relative to `dir`, reporting the ones that can't be read.
    pub fn load_images(&mut self, dir: &Path) {
        let mut linked = Vec::new();
        self.load_images_with(|src| {
            let file = dir.join(src);
            let bytes = std::fs::read(&file).map_err(|e| e.to_string());
            linked.push(file);
            bytes
        });
        self.linked.extend(linked);
    }

    /// Loads the images of `img` elements whose `src` isn't loaded yet, as [`Document::load_images`] does, from
    /// `read`, which returns an image file's bytes from its `src` or why it can't: for a host that keeps its files
    /// somewhere other than a directory.
    pub fn load_images_with(&mut self, mut read: impl FnMut(&str) -> Result<Vec<u8>, String>) {
        let mut srcs: Vec<(String, SourceId, Span)> = Vec::new();
        let mut want = |src: &str, source, span| {
            if !self.media.sources.contains_key(src) && !srcs.iter().any(|(s, ..)| s == src) {
                srcs.push((src.to_string(), source, span));
            }
        };
        for &n in &self.imgs {
            if let Some(src) = self.attr(n, "src") {
                want(src, self.page, self.tree.node(n).span);
            }
        }
        // Background images, in the sheets (whether a rule matches yet or not) and in inline styles.
        let urls = |decls: &[sprig_style::sheet::Declaration], want: &mut dyn FnMut(&str, Span)| {
            for d in decls {
                if let Decl::BackgroundImage(Some(layers)) = &d.decl {
                    for layer in layers.iter() {
                        if let BgImage::Url(src) = layer {
                            want(src, d.span);
                        }
                    }
                }
            }
        };
        for sheet in &self.sheets {
            for rule in &sheet.rules {
                urls(&rule.declarations, &mut |src, span| want(src, sheet.source, span));
            }
        }
        if let Some(style) = self.atoms.get("style") {
            for n in self.tree.descendants(self.tree.root()) {
                let Some(text) = self
                    .tree
                    .element(n)
                    .and_then(|e| e.attr(style))
                    .map(|a| a.value.as_str())
                else {
                    continue;
                };
                if text.contains("url(") {
                    let decls = sprig_style::parse_inline(text, self.page, 0, &mut Vec::new());
                    let span = self.tree.node(n).span;
                    urls(&decls, &mut |src, _| want(src, self.page, span));
                }
            }
        }
        for (src, source, span) in srcs {
            let result = read(&src).and_then(|bytes| self.load_image(&src, &bytes).map_err(|e| e.to_string()));
            if let Err(e) = result {
                self.parse_diagnostics.push(Diagnostic::error(
                    "missing-image",
                    source,
                    span,
                    format!("can't load the image `{src}`: {e}"),
                ));
            }
        }
    }

    /// Loads (or replaces) the image that `img` elements with `src`, and backgrounds with `url(src)`, show, from an
    /// image file's bytes, in any format [`sprig_image::Image::decode`] reads.
    pub fn load_image(&mut self, src: &str, bytes: &[u8]) -> Result<(), sprig_image::Error> {
        let image = sprig_image::Image::decode(bytes)?;
        self.set_image(src, Arc::new(image));
        Ok(())
    }

    /// Sets (or replaces) the image that `img` elements with `src`, and backgrounds with `url(src)`, show: one
    /// decoded already, or made from pixels ([`sprig_image::Image::from_rgba8`]), or shared with other documents.
    pub fn set_image(&mut self, src: &str, image: Arc<sprig_image::Image>) {
        let before = self.media.sources.insert(src.to_string(), image);
        if before.is_none_or(|b| !Arc::ptr_eq(&b, &self.media.sources[src])) {
            self.find_shown();
            self.repaint_backgrounds(src);
        }
    }

    /// Forgets the image `img` elements with `src`, and backgrounds with `url(src)`, show: they're empty until
    /// it's set again.
    pub fn remove_image(&mut self, src: &str) {
        if self.media.sources.remove(src).is_some() {
            self.find_shown();
            self.repaint_backgrounds(src);
        }
    }

    /// Repaints the boxes whose background shows the image `src` names, at the next update.
    fn repaint_backgrounds(&mut self, src: &str) {
        let Some((frame, _)) = &self.current else {
            return;
        };
        let styles = &frame.styles;
        let shows = |n: NodeId| {
            styles
                .get(n)
                .and_then(|s| s.background_image.as_ref())
                .is_some_and(|l| l.iter().any(|l| matches!(l, BgImage::Url(u) if &**u == src)))
        };
        let nodes = self.tree.descendants(self.tree.root()).filter(|&n| shows(n));
        self.repainted.extend(nodes);
    }

    /// Finds again the image each `img` element shows, for paint and layout (see [`Media::images`]): those whose
    /// image changed are laid out and painted again, sized by their new image's natural size.
    fn find_shown(&mut self) {
        let Some(src) = self.atoms.get("src") else {
            return;
        };
        let mut shown = std::mem::take(&mut self.media.images);
        let before = std::mem::take(&mut shown);
        for &n in &self.imgs {
            let image = self
                .tree
                .element(n)
                .and_then(|e| e.attr(src))
                .and_then(|s| self.media.sources.get(s.value.as_str()));
            if let Some(image) = image {
                shown.insert(n, Arc::clone(image));
            }
        }
        let sizes = self.current.as_mut().map(|c| &mut c.0.styles.natural_sizes);
        let mut changed: Vec<NodeId> = Vec::new();
        for (&n, image) in &shown {
            if before.get(&n).is_none_or(|b| b != image) {
                changed.push(n);
            }
        }
        changed.extend(before.keys().filter(|n| !shown.contains_key(n)));
        if let Some(sizes) = sizes {
            for &n in &changed {
                match shown.get(&n) {
                    Some(image) => sizes.insert(n, natural_size(image)),
                    None => sizes.remove(&n),
                };
            }
        }
        for &n in &changed {
            self.svgs_changed.push(n);
            self.texts_changed.push(n);
        }
        self.media.images = shown;
    }

    /// Sets the clock animations play by, in seconds from when they start. The next [`Document::update`]
    /// repaints the ones whose frame moved.
    pub fn set_time(&mut self, seconds: f64) {
        let before = std::mem::replace(&mut self.media.time, seconds);
        // Copies of an animation (a list of spinners) find whether its frame moved once.
        let mut last: Option<(*const Animation, bool, bool)> = None;
        let moved = self.media.playing.iter().filter_map(|(&n, p)| {
            let a = Arc::as_ptr(&p.animation);
            let moved = match last {
                Some((b, looping, moved)) if b == a && looping == p.looping => moved,
                _ => {
                    let moved = p.animation.frame_at(before, p.looping) != p.animation.frame_at(seconds, p.looping);
                    last = Some((a, p.looping, moved));
                    moved
                }
            };
            moved.then_some(n)
        });
        self.svgs_changed.extend(moved);
        // Transitions run in the renderers, from the list's time: nothing is painted again for them, but for a
        // transform with something inside that rewriting it alone can't move (paint doesn't tie it).
        if let Some((frame, _)) = &mut self.current {
            frame.display_list.time = seconds;
            if seconds != before {
                let list = &frame.display_list;
                let pinned = self.media.tracks.iter().enumerate().filter(|(k, t)| {
                    t.property == Animatable::Transform && !list.animated.iter().any(|a| a.1 as usize == *k)
                });
                self.translated.extend(pinned.map(|(_, t)| t.node));
            }
        }
        self.advance_input(seconds, seconds - before);
    }

    /// The clock's time.
    pub fn time(&self) -> f64 {
        self.media.time
    }

    /// Whether an animation is still playing at the current time: one that loops, or hasn't reached its end, or a
    /// transition that hasn't; or input moves on by itself (a held direction repeating, a fling, a gamepad's
    /// stick scrolling). A host keeps advancing the clock and drawing frames while it is.
    pub fn is_animating(&self) -> bool {
        let time = self.media.time;
        self.media
            .playing
            .values()
            .any(|p| p.looping || time < p.animation.duration())
            || !self.media.tracks.is_empty()
            || !self.media.ramps.is_empty()
            || self.input.moving()
            || self.draws_effects()
    }

    /// Whether the page draws a registered effect, whose frames change with the time.
    fn draws_effects(&self) -> bool {
        !self.media.effects.is_empty()
            && self
                .current
                .as_ref()
                .is_some_and(|(frame, _)| frame.display_list.cmds.iter().any(|c| matches!(c, Cmd::Effect { .. })))
    }

    /// Registers `effect` as `name`, for `effect: <name>` in a page's styles, replacing one registered as that
    /// before. Its parameters are custom properties, `--<name>-<param>`: set in style sheets, inherited, and set
    /// live like any style (an inline style, a class). The next update draws the page anew.
    ///
    /// ```
    /// # use sprig_document::Document;
    /// let mut doc = Document::from_html(
    ///     "page",
    ///     r#"<div style="width: 80px; height: 40px; effect: lightning; --lightning-color: gold"></div>"#,
    /// );
    /// doc.register_effect("lightning", sprig_fx::lightning::Lightning::default());
    /// assert!(doc.effects().get("lightning").is_some());
    /// ```
    pub fn register_effect(&mut self, name: &str, effect: impl sprig_fx::effect::Effect) {
        self.media.effects.register(name, effect);
        self.current = None;
    }

    /// Takes away the effect registered as `name`; returns whether there was one. The next update draws the page
    /// anew, without it.
    pub fn unregister_effect(&mut self, name: &str) -> bool {
        let had = self.media.effects.unregister(name);
        if had {
            self.current = None;
        }
        had
    }

    /// Registers every effect in `effects` in place of those registered before: a host's set, given to each
    /// document it opens. The next update draws the page anew.
    pub fn set_effects(&mut self, effects: sprig_fx::effect::Effects) {
        if !sprig_fx::effect::Effects::same(&self.media.effects, &effects) {
            self.media.effects = effects;
            self.current = None;
        }
    }

    /// The effects registered (see [`Document::register_effect`]).
    pub fn effects(&self) -> &sprig_fx::effect::Effects {
        &self.media.effects
    }

    /// The running transitions, in order of element and property.
    pub fn transitions(&self) -> &[Track] {
        &self.media.tracks
    }

    /// Appends a copy of `template` and its subtree to `parent`. The next update takes it in.
    pub(crate) fn append_clone(&mut self, parent: NodeId, template: NodeId) -> NodeId {
        let copy = self.tree.clone_subtree(template);
        self.tree.append(parent, copy);
        self.added(parent, copy, false);
        copy
    }

    /// Appends a new, empty element to `parent`. The next update takes it in.
    pub(crate) fn append_element(&mut self, parent: NodeId, tag: &str) -> NodeId {
        let node = self.build_element(tag, &[]);
        self.tree.append(parent, node);
        self.added(parent, node, false);
        node
    }

    /// Records that nodes were added, moved or removed.
    pub(crate) fn restructured(&mut self) {
        self.restructured = true;
        self.scroll_ranges.clear();
        self.extents.clear();
        self.extents_stale = true;
        self.lotties = find_lotties(&self.tree, &self.atoms);
        self.has_svg = has_svg(&self.tree, &self.atoms);
        self.find_playing();
        self.imgs = find_tagged(&self.tree, &self.atoms, "img");
        self.find_shown();
    }

    /// Finds again what each `lottie` element plays, for paint and the clock (see [`Media::playing`]).
    fn find_playing(&mut self) {
        let [src, looping] = self.lottie_attrs;
        let playing = &mut self.media.playing;
        playing.clear();
        for &n in &self.lotties {
            let Some(e) = self.tree.element(n) else { continue };
            let Some(animation) = e.attr(src).and_then(|s| self.media.animations.get(s.value.as_str())) else {
                continue;
            };
            playing.insert(
                n,
                Playing {
                    animation: Arc::clone(animation),
                    looping: e.attr(looping).is_some_and(|a| a.value != "false"),
                },
            );
        }
    }

    /// The `lottie` elements.
    fn lotties(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.lotties.iter().copied()
    }

    fn attr(&self, node: NodeId, name: &str) -> Option<&str> {
        let a = self.atoms.get(name)?;
        self.tree.element(node)?.attr(a).map(|a| a.value.as_str())
    }

    /// Loads `<link rel="stylesheet">` targets relative to `dir`, reporting the ones that can't be read.
    pub fn load_links(&mut self, dir: &Path) {
        let mut linked = Vec::new();
        self.load_links_with(|href| {
            let file: PathBuf = dir.join(href);
            let css = std::fs::read_to_string(&file).map_err(|e| e.to_string());
            let name = file.display().to_string();
            linked.push(file);
            css.map(|css| (name, css))
        });
        self.linked.extend(linked);
    }

    /// Loads the style sheets that `link` elements name, as [`Document::load_links`] does, from `read`, which
    /// returns a sheet's name (what its diagnostics call it) and text from its `href`, or why it can't: for a
    /// host that keeps its files somewhere other than a directory.
    pub fn load_links_with(&mut self, mut read: impl FnMut(&str) -> Result<(String, String), String>) {
        for link in std::mem::take(&mut self.pending_links) {
            match read(&link.href) {
                Ok((name, css)) => self.set_stylesheet(&name, &css),
                Err(e) => self.parse_diagnostics.push(Diagnostic::error(
                    "missing-stylesheet",
                    self.page,
                    link.span,
                    format!("can't read the style sheet `{}`: {e}", link.href),
                )),
            }
        }
    }

    /// Adds an author style sheet, or replaces the one already added under `name`: the way to live-update
    /// styles.
    pub fn set_stylesheet(&mut self, name: &str, css: &str) {
        let source = self.sources.add(name, css);
        let mut diagnostics = Vec::new();
        let sheet = parse_sheet(css, source, 0, Origin::Author, &mut self.atoms, &mut diagnostics);
        let info = SheetInfo {
            name: name.into(),
            diagnostics,
        };
        match self.sheet_info.iter().position(|s| s.name == name) {
            Some(i) => {
                self.sheets[i] = sheet;
                self.sheet_info[i] = info;
            }
            None => {
                self.sheets.push(sheet);
                self.sheet_info.push(info);
            }
        }
        self.index = None;
    }

    /// The style sheet and animation files the page links to, whether or not they could be read: what a live host watches,
    /// along with the page.
    pub fn linked_files(&self) -> &[PathBuf] {
        &self.linked
    }

    /// Adds a font face for `font-family: <family>`.
    pub fn add_font(&mut self, family: &str, data: Vec<u8>, info: FaceInfo) -> bool {
        self.current = None;
        self.engine.add_face(family, data, info).is_some()
    }

    /// Whether font families are also looked for among the fonts installed on the machine, as a browser looks for
    /// them, with the platform's fallback fonts for characters the chosen font lacks. Off by default, so every
    /// machine draws a page the same way; see [`TextEngine::set_system_fonts`].
    pub fn set_system_fonts(&mut self, on: bool) {
        if self.engine.system_fonts() != on {
            self.current = None;
            self.engine.set_system_fonts(on);
        }
    }

    /// Takes back the ranges a [`Damage::Paint`] handed out, once drawn, for the next update to fill rather
    /// than allocate its own: a host that gives them back makes no allocation for them frame to frame.
    pub fn give_back(&mut self, ranges: Vec<Range<usize>>) {
        if let Some((_, index)) = &mut self.current {
            index.give_back(ranges);
        }
    }

    /// Takes back what a [`Damage::Splice`] handed out, as [`Document::give_back`] does ranges.
    pub fn give_back_splice(&mut self, splice: Splice) {
        if let Some((_, index)) = &mut self.current {
            index.give_back_splice(splice);
        }
    }

    /// Takes back whatever `damage` handed out ([`Document::give_back`], [`Document::give_back_splice`]).
    pub fn give_back_damage(&mut self, damage: Damage) {
        match damage {
            Damage::Paint(ranges) => self.give_back(ranges),
            Damage::Splice(splice) => self.give_back_splice(splice),
            Damage::None | Damage::Full => {}
        }
    }

    /// What the document splits big batches of work across threads with (a thousand texts changing at once, a
    /// first layout): rayon's global pool by default (feature `threads`), or your engine's own job system, or
    /// [`Pool::serial`] to keep everything on the thread that updates the document. Small changes run on that
    /// thread whatever this is.
    pub fn set_jobs(&mut self, jobs: Pool) {
        self.layouter.set_jobs(jobs);
    }

    /// The fonts and shaper, for a GPU renderer to rasterize glyphs with.
    pub fn engine_mut(&mut self) -> &mut TextEngine {
        &mut self.engine
    }

    /// Problems in the markup and style sheets.
    pub fn diagnostics(&self) -> Vec<Diagnostic> {
        let mut all = self.parse_diagnostics.clone();
        for s in &self.sheet_info {
            all.extend(s.diagnostics.iter().cloned());
        }
        all
    }

    pub fn sources(&self) -> &Sources {
        &self.sources
    }

    pub fn tree(&self) -> &Tree {
        &self.tree
    }

    pub fn atoms(&self) -> &Atoms {
        &self.atoms
    }

    /// Diagnostics as compiler-style text.
    pub fn render_diagnostics(&self, diagnostics: &[Diagnostic]) -> String {
        diag::render_text(diagnostics, &self.sources)
    }

    /// Diagnostics as JSON.
    pub fn render_diagnostics_json(&self, diagnostics: &[Diagnostic]) -> String {
        diag::render_json(diagnostics, &self.sources)
    }

    /// Computes styles, lays out and paints, from scratch.
    pub fn frame(&mut self, viewport: Viewport) -> Frame {
        self.run(viewport, false).0
    }

    /// Brings the live frame up to date with every change since the last update, for `viewport`, and returns
    /// what changed in its display list. The first update, and any after a style sheet or font was added,
    /// runs the whole pipeline.
    ///
    /// It also starts the next frame's [`Document::events`], and lists where animations got to in
    /// [`Document::animation_events`].
    pub fn update(&mut self, viewport: Viewport) -> Damage {
        self.next_frame_events();
        self.next_frame_drops();
        let damage = self.update_pass(viewport);
        // Carets and on-screen keyboards go where the text and fields were laid out: translates, painted by a
        // second pass with nothing to restyle or lay out but a selection's width.
        if !self.fields.placing() || !self.place_marks() {
            return damage;
        }
        field::join(damage, self.update_pass(viewport))
    }

    fn update_pass(&mut self, viewport: Viewport) -> Damage {
        let mut work = std::mem::take(&mut self.work);
        std::mem::swap(&mut self.restyle, &mut work.roots);
        self.restyle_at.clear();
        std::mem::swap(&mut self.texts_changed, &mut work.texts_changed);
        std::mem::swap(&mut self.svgs_changed, &mut work.svgs_changed);
        std::mem::swap(&mut self.scrolled, &mut work.scrolled);
        std::mem::swap(&mut self.translated, &mut work.translated);
        work.translated.sort_unstable();
        work.translated.dedup();
        std::mem::swap(&mut self.repainted, &mut work.repainted);
        let damage = self.update_with(viewport, &mut work);
        work.clear();
        self.work = work;
        damage
    }

    /// [`Document::update`]'s work, with the changes it takes in and its lists.
    fn update_with(&mut self, viewport: Viewport, work: &mut UpdateWork) -> Damage {
        let UpdateWork {
            roots,
            texts_changed,
            svgs_changed,
            scrolled,
            translated,
            repainted,
            moved,
            nodes,
            texts,
            changes,
            path,
        } = work;
        let Some((frame, paint_index)) = self
            .current
            .as_mut()
            .filter(|_| self.index.is_some() && !self.restructured)
        else {
            self.current = Some(self.run(viewport, true));
            return Damage::Full;
        };
        let resized = frame.viewport != viewport;
        if resized && frame.styles.viewport_dependent {
            self.current = Some(self.run(viewport, true));
            return Damage::Full;
        }
        // What was added or moved is styled whole. When a selector tests where a child is among its siblings, so
        // are the elements it was added to if one tests it of an ancestor; if selectors test it only of the
        // element they style, each child of theirs is matched again, and its subtree restyled as its style says.
        let spliced = !self.splices.is_empty();
        if spliced {
            let index = self.index.as_ref().expect("the rule index");
            let (positional, deep) = (index.positional(), index.positional_ancestors());
            let parents: &[NodeId] = if positional && deep { &self.splices.parents } else { &[] };
            for &node in self.splices.inserted.iter().chain(&self.splices.moved).chain(parents) {
                if self.tree.element(node).is_none() {
                    continue;
                }
                match roots.iter_mut().find(|r| r.node == node) {
                    Some(r) => r.deep = true,
                    None => roots.push(RestyleRoot { node, deep: true }),
                }
            }
            self.splices.inserted.sort_unstable();
            if positional && !deep {
                for &p in &self.splices.parents {
                    if self.tree.get(p).is_none() {
                        continue;
                    }
                    for node in self.tree.children(p) {
                        // What was added is styled whole already; anything else in twice is only styled twice.
                        if self.tree.element(node).is_some() && self.splices.inserted.binary_search(&node).is_err() {
                            roots.push(RestyleRoot { node, deep: false });
                        }
                    }
                }
            }
        }
        if !roots.is_empty() {
            sprig_style::restyle_into(
                CascadeInput {
                    tree: &self.tree,
                    atoms: &mut self.atoms,
                    sheets: &self.sheets,
                    index: self.index.as_ref().expect("the rule index"),
                    source: self.page,
                    viewport: (viewport.width, viewport.height),
                },
                &mut frame.styles,
                roots,
                &mut frame.diagnostics,
                changes,
            );
        }
        // Keyframe animations start, change or stop with the styles, and end with the clock; so do transitions.
        // The boxes whose drawing that changes (painted or not, in a layer or not) are painted again.
        let animated = (!changes.is_empty() || !self.animating.idle(&self.media))
            && self.animating.sync(
                &mut self.media,
                &animate::Ctx {
                    styles: &frame.styles,
                    sheets: &self.sheets,
                    tree: &self.tree,
                    viewport: (viewport.width, viewport.height),
                    layout: &frame.layout,
                },
                changes.iter().map(|c| c.node),
                translated,
            );
        let mut from = std::mem::take(&mut frame.styles.transition_from);
        let transitioned = animated
            | (!from.is_empty() || !self.media.tracks.is_empty() || !self.media.ramps.is_empty())
            && transition(
                &mut self.media,
                &frame.styles,
                &frame.layout,
                (viewport.width, viewport.height),
                &mut from,
                !changes.is_empty(),
                translated,
            );
        frame.styles.transition_from = from;
        // A restyled box may clip what it didn't: what scrolled containers' content reaches is measured again.
        if !changes.is_empty() {
            self.extents.clear();
            self.extents_stale = true;
        }
        // What layout has to take in: styles that change it (or that appeared or went away), and text; but for
        // what was added, which is laid out from its new styles and text.
        moved.extend(changes.iter().filter(|c| c.layout).map(|c| c.node));
        moved.append(texts_changed);
        if spliced {
            let (tree, inserted) = (&self.tree, &self.splices.inserted);
            moved.retain(|&n| {
                !std::iter::once(n)
                    .chain(tree.ancestors(n))
                    .any(|a| inserted.binary_search(&a).is_ok())
            });
        }
        let relayout = resized || spliced || !moved.is_empty();
        let size = (viewport.width, viewport.height);
        // What paint has to redo: the restyled elements, and what moved.
        nodes.extend(changes.iter().map(|c| c.node));
        // What's drawn in an svg is painted with the svg's box (in a document with one).
        if self.has_svg
            && let Some(svg) = self.atoms.get("svg")
        {
            svg_roots(&self.tree, svg, nodes, path, svgs_changed);
            // What reads from an svg (a use, a clip path, a gradient) is repainted when any svg changes.
            let readers = paint_index.readers();
            if !readers.is_empty()
                && svgs_changed
                    .iter()
                    .any(|&n| self.tree.element(n).is_some_and(|e| e.tag == svg))
            {
                nodes.extend_from_slice(readers);
            }
        }
        // Moved boxes are repainted as restyled ones are.
        let restyled = !changes.is_empty()
            || !svgs_changed.is_empty()
            || !translated.is_empty()
            || !repainted.is_empty()
            || transitioned;
        nodes.append(translated);
        nodes.append(repainted);
        let mut patchable = true;
        // Whether the list took the layout's new shape in a splice: then the whole list is new to a renderer.
        let mut reshaped = false;
        // Whether the layout was made again rather than changed in place.
        let mut replaced = false;
        if relayout {
            self.scroll_ranges.clear();
            frame.viewport = viewport;
            // Structure edits are spliced into the layout tree (or it's built again).
            if spliced {
                let splice = sprig_layout::Splice {
                    parents: &self.splices.parents,
                    removed: &self.splices.removed,
                };
                self.layouter.splice(
                    &self.tree,
                    &self.atoms,
                    &frame.styles,
                    &mut self.engine,
                    viewport,
                    splice,
                    &mut frame.layout,
                );
                self.splices.clear();
            }
            // Texts that move nothing are laid out again in place; anything else makes a new layout, compared
            // with the old for what moved.
            let boxes = nodes.len();
            match self.layouter.update(
                &self.tree,
                &self.atoms,
                &frame.styles,
                &mut self.engine,
                viewport,
                moved,
                &mut frame.layout,
                nodes,
                texts,
            ) {
                Some(layout) => {
                    replaced = true;
                    let old = std::mem::replace(&mut frame.layout, layout);
                    let (restyled, laid_out) = (nodes.len(), texts.len());
                    patchable = layout_moves(&old, &frame.layout, paint_index, nodes, texts);
                    if !patchable {
                        nodes.truncate(restyled);
                        texts.truncate(laid_out);
                    }
                    clamp_scrolls(
                        &frame.styles,
                        &frame.layout,
                        &mut self.media,
                        nodes,
                        &mut self.scroll_ranges,
                        &mut self.extents,
                        true,
                        None,
                    );
                    self.extents_stale = false;
                    // Rows added to a scroll container or taken out of it are spliced into the list, with
                    // where they went, and what moved patched after.
                    if !patchable {
                        reshaped = sprig_paint::splice(
                            &mut frame.display_list,
                            paint_index,
                            &old,
                            nodes,
                            texts,
                            &self.tree,
                            &self.atoms,
                            &frame.styles,
                            &frame.layout,
                            &mut self.engine,
                            size,
                            &self.media,
                        );
                        patchable = reshaped;
                    }
                    self.layouter.recycle(old);
                }
                // Boxes or texts laid out again in place: how far what they're in scrolls may have changed.
                None if (nodes.len() > boxes || !texts.is_empty())
                    && (self.extents_stale || !self.extents.is_empty()) =>
                {
                    clamp_scrolls(
                        &frame.styles,
                        &frame.layout,
                        &mut self.media,
                        nodes,
                        &mut self.scroll_ranges,
                        &mut self.extents,
                        self.extents_stale,
                        Some((boxes, texts.as_slice())),
                    );
                    self.extents_stale = false;
                }
                None => {}
            }
            // Transform animations of percentages of boxes that changed size are worked out again.
            self.animating.resize(
                &mut self.media,
                &animate::Ctx {
                    styles: &frame.styles,
                    sheets: &self.sheets,
                    tree: &self.tree,
                    viewport: (viewport.width, viewport.height),
                    layout: &frame.layout,
                },
                nodes,
            );
        } else if !restyled && !self.selections.stale {
            if scrolled.is_empty() {
                return Damage::None;
            }
            // Scrolling alone rewrites each scroll container's transform.
            if let Some(ranges) = sprig_paint::scroll(
                &mut frame.display_list,
                paint_index,
                &frame.layout,
                &frame.styles,
                &self.media,
                scrolled,
            ) {
                return if ranges.is_empty() {
                    Damage::None
                } else {
                    Damage::Paint(ranges)
                };
            }
            // Into a chunk that draws other children: those that left go and those that came are drawn, and then
            // the content moves; a list that took other children is new whatever finishes it.
            reshaped = sprig_paint::slide(
                &mut frame.display_list,
                paint_index,
                scrolled,
                &self.tree,
                &self.atoms,
                &frame.styles,
                &frame.layout,
                &mut self.engine,
                size,
                &self.media,
            );
            if reshaped
                && let Some(ranges) = sprig_paint::scroll(
                    &mut frame.display_list,
                    paint_index,
                    &frame.layout,
                    &frame.styles,
                    &self.media,
                    scrolled,
                )
            {
                return paint_index.take_splice(ranges).map_or(Damage::Full, Damage::Splice);
            }
        }
        // Selected text is highlighted where it's laid out now: the texts whose highlights changed are drawn
        // again, and every text when the layout was made again (their indices may have moved).
        if self.selections.stale || (relayout && (self.selections.any() || !self.media.highlights.is_empty())) {
            self.selections.stale = false;
            let changed = select::highlights(
                &self.selections,
                &frame.layout,
                &frame.styles,
                &mut self.media.highlights,
                texts,
            );
            if replaced && (changed || !self.media.highlights.is_empty()) {
                patchable = false;
            }
        }
        nodes.extend_from_slice(scrolled);
        if patchable {
            nodes.sort_unstable();
            nodes.dedup();
            // Boxes that only draw something else in their content box (an animation's next frame, an svg's
            // drawing), unless they're repainted whole anyway.
            svgs_changed.sort_unstable();
            svgs_changed.dedup();
            svgs_changed.retain(|n| nodes.binary_search(n).is_err());
            if let Some(ranges) = sprig_paint::patch(
                &mut frame.display_list,
                paint_index,
                nodes,
                svgs_changed,
                texts,
                &self.tree,
                &self.atoms,
                &frame.styles,
                &frame.layout,
                &mut self.engine,
                size,
                &self.media,
            ) {
                if reshaped {
                    paint_index.give_back(ranges);
                    return Damage::Full;
                }
                return if ranges.is_empty() {
                    Damage::None
                } else {
                    Damage::Paint(ranges)
                };
            }
        }
        sprig_paint::rebuild(
            &mut frame.display_list,
            paint_index,
            &self.tree,
            &self.atoms,
            &frame.styles,
            &frame.layout,
            &mut self.engine,
            size,
            &self.media,
        );
        Damage::Full
    }

    /// The live frame, as of the last [`Document::update`].
    pub fn current(&self) -> Option<&Frame> {
        self.current.as_ref().map(|c| &c.0)
    }

    /// Records into `delta` what the update that returned `damage` changed in the live frame's display list,
    /// [`scaled`](DisplayList::scaled) by `scale`, with the fonts the text engine gained: for a renderer on
    /// another thread, which applies it to its [`Mirror`] and patches (or prepares) from that. Record every
    /// update's delta, in order, and apply them all; [`Damage::None`] records the clock alone. When `scale`
    /// differs from the last delta's, pass [`Damage::Full`]: every command is scaled anew.
    ///
    /// # Panics
    ///
    /// Before the first [`Document::update`].
    pub fn record_delta(&mut self, damage: &Damage, scale: f32, delta: &mut FrameDelta) {
        let frame = &self.current.as_ref().expect("a frame: record after an update").0;
        let changed = match damage {
            Damage::None => Some(&[][..]),
            Damage::Paint(ranges) => Some(&ranges[..]),
            Damage::Splice(splice) => {
                delta.record_splice(
                    &frame.display_list,
                    splice,
                    scale,
                    self.engine.glyph_fonts(),
                    &mut self.fonts_sent,
                );
                return;
            }
            Damage::Full => None,
        };
        delta.record(
            &frame.display_list,
            changed,
            scale,
            self.engine.glyph_fonts(),
            &mut self.fonts_sent,
        );
    }

    /// The live frame with the text engine, for a renderer to draw the frame's display list (rasterizing new
    /// glyphs with the engine) without copying it.
    pub fn current_with_engine(&mut self) -> Option<(&Frame, &mut TextEngine)> {
        Some((&self.current.as_ref()?.0, &mut self.engine))
    }

    /// The page's `<body>`, if it has one: a [`Document::new`] one does.
    pub fn body(&self) -> Option<NodeId> {
        let body = self.atoms.get("body")?;
        self.tree
            .descendants(self.tree.root())
            .find(|&n| self.tree.element(n).is_some_and(|e| e.tag == body))
    }

    /// The first element with `id`.
    pub fn element_by_id(&self, id: &str) -> Option<NodeId> {
        let id = self.atoms.get(id)?;
        self.tree
            .descendants(self.tree.root())
            .find(|&n| self.tree.element(n).is_some_and(|e| e.id == Some(id)))
    }

    /// Adds or removes a class. Returns whether the element's classes changed.
    pub fn set_class(&mut self, node: NodeId, class: &str, on: bool) -> bool {
        let class = self.atoms.intern(class);
        let Some(e) = self.tree.element_mut(node) else {
            return false;
        };
        if e.has_class(class) == on {
            return false;
        }
        if on {
            e.classes.push(class);
        } else {
            e.classes.retain(|&c| c != class);
        }
        // The attribute spelled again from the classes, in place.
        let name = self.atoms.intern("class");
        let at = match e.attrs.iter().position(|a| a.name == name) {
            Some(i) => i,
            None => {
                e.attrs.push(Attr {
                    name,
                    value: "".into(),
                    value_span: Span::default(),
                });
                e.attrs.len() - 1
            }
        };
        let value = &mut e.attrs[at].value;
        value.clear();
        for (k, &c) in e.classes.iter().enumerate() {
            if k > 0 {
                value.push(' ');
            }
            value.push_str(self.atoms.name(c));
        }
        self.restyle_from(node, &[Feature::Class(class)]);
        true
    }

    /// Turns an element's own interaction state on or off (`:hover`, `:active`, `:focus` and the rest), apart
    /// from any user's. Hosts mostly move users' states instead, which keep these in step with them and set
    /// them on ancestors too, as CSS does: see [`Document::set_hovered`], [`Document::set_pressed`] and
    /// [`Document::focus`].
    pub fn set_state(&mut self, node: NodeId, state: ElementState, on: bool) -> bool {
        let Some(n) = self.tree.get_mut(node) else { return false };
        if !matches!(n.kind, NodeKind::Element(_)) || n.state.contains(state) == on {
            return false;
        }
        n.state.set(state, on);
        self.restyle_from(node, &[Feature::State]);
        true
    }

    /// Sets an attribute, or removes it with `None`. `class` and `id` set the element's classes and id too.
    /// Names are kept lowercase, as markup keeps them (SVG's `viewBox` is `viewbox`).
    pub fn set_attr(&mut self, node: NodeId, name: &str, value: Option<&str>) -> bool {
        let lower;
        let name = if name.bytes().any(|b| b.is_ascii_uppercase()) {
            lower = name.to_ascii_lowercase();
            lower.as_str()
        } else {
            name
        };
        let name_atom = self.atoms.intern(name);
        let Some(e) = self.tree.element(node) else { return false };
        if e.attr(name_atom).map(|a| a.value.as_str()) == value {
            return false;
        }
        let mut features = std::mem::take(&mut self.features);
        features.clear();
        features.push(Feature::Attr(name_atom));
        match name {
            "class" => {
                let new: sprig_dom::Classes = value
                    .unwrap_or("")
                    .split_ascii_whitespace()
                    .map(|c| self.atoms.intern(c))
                    .collect();
                let e = self.tree.element_mut(node).expect("an element");
                features.extend(e.classes.iter().chain(&new).map(|&c| Feature::Class(c)));
                e.classes = new;
            }
            "id" => {
                let new = value.map(|v| self.atoms.intern(v));
                let e = self.tree.element_mut(node).expect("an element");
                features.extend(e.id.into_iter().chain(new).map(Feature::Id));
                e.id = new;
            }
            // `:disabled` and `:enabled` read it.
            "disabled" => features.push(Feature::State),
            _ => {}
        }
        set_attr_value(self.tree.element_mut(node).expect("an element"), name_atom, value);
        self.restyle_from(node, &features);
        self.features = features;
        // These say whether it can have the focus.
        if matches!(name, "disabled" | "tabindex" | "href") {
            self.check_focus(node);
        }
        if self
            .atoms
            .get("lottie")
            .is_some_and(|l| self.tree.element(node).is_some_and(|e| e.tag == l))
        {
            self.svgs_changed.push(node);
            if matches!(name, "width" | "height") {
                self.texts_changed.push(node);
            }
            if matches!(name, "src" | "loop") {
                self.find_playing();
            }
        }
        if matches!(name, "src" | "width" | "height")
            && self
                .atoms
                .get("img")
                .is_some_and(|l| self.tree.element(node).is_some_and(|e| e.tag == l))
        {
            if name == "src" {
                self.find_shown();
            } else {
                self.texts_changed.push(node);
            }
        }
        if let Some(svg) = svg_root(&self.tree, &self.atoms, node) {
            self.svgs_changed.push(svg);
            // An svg's size comes from these.
            if svg == node && matches!(name, "width" | "height" | "viewbox") {
                self.texts_changed.push(node);
            }
        }
        if matches!(name, "value" | "placeholder" | "type") {
            self.field_attr_changed(node, name);
        }
        true
    }

    /// Replaces a text node's text. Returns whether it changed.
    pub fn set_text(&mut self, node: NodeId, text: &str) -> bool {
        let Some(n) = self.tree.get_mut(node) else { return false };
        match &mut n.kind {
            NodeKind::Text(t) if t != text => t.set(text),
            _ => return false,
        }
        // Text in an svg is part of its drawing, which repaints; layout doesn't see it.
        let svg = if self.has_svg {
            svg_root(&self.tree, &self.atoms, node)
        } else {
            None
        };
        match svg {
            Some(svg) => self.svgs_changed.push(svg),
            None => self.texts_changed.push(node),
        }
        true
    }

    /// The topmost element at a point of the live frame, in page pixels; `None` outside every box, or when
    /// there's no frame yet. Over text, it's the innermost inline element the glyph there is in (a link, a
    /// `span`). Elements with `pointer-events: none` or that aren't visible are passed over. A transformed
    /// element is hit where it's drawn.
    pub fn hit_test(&self, x: f32, y: f32) -> Option<NodeId> {
        self.hit_test_without(x, y, None)
    }

    /// [`Document::hit_test`] as if `skip`, and everything in it, weren't there: what's under an element being
    /// dragged.
    pub(crate) fn hit_test_without(&self, x: f32, y: f32, skip: Option<NodeId>) -> Option<NodeId> {
        let (frame, _) = self.current.as_ref()?;
        /// The innermost inline element of text `t` whose glyph is at the point.
        fn inline_at(frame: &Frame, t: usize, x: f32, y: f32) -> Option<NodeId> {
            let t = &frame.layout.texts[t];
            let spans = &t.content.spans;
            if spans.is_empty() {
                return None;
            }
            let p = &t.paragraph;
            let (x, y) = (x - t.rect.x, y - t.rect.y);
            let line = p.lines.iter().find(|l| y >= l.top && y < l.top + l.height)?;
            let shift = t.shift(line);
            let g = p.glyphs[line.glyphs.clone()]
                .iter()
                .find(|g| x >= g.x + shift && x < g.x + shift + g.advance)?;
            let at = g.cluster as usize;
            spans
                .iter()
                .rev()
                .filter(|s| s.range.contains(&at))
                .min_by_key(|s| s.range.len())
                .map(|s| s.node)
                .filter(|&n| {
                    frame
                        .styles
                        .get(n)
                        .is_some_and(|s| s.pointer_events != PointerEvents::None && s.visibility == Visibility::Visible)
                })
        }
        fn search(
            frame: &Frame,
            media: &Media,
            items: &[Item],
            x: f32,
            y: f32,
            skip: Option<NodeId>,
        ) -> Option<NodeId> {
            let viewport = (frame.viewport.width, frame.viewport.height);
            for &item in items.iter().rev() {
                let i = match item {
                    Item::Box(i) => i,
                    Item::Text(t) => match inline_at(frame, t, x, y) {
                        Some(n) => return Some(n),
                        None => continue,
                    },
                };
                let b = &frame.layout.boxes[i];
                if Some(b.node) == skip {
                    continue;
                }
                let style = frame.styles.get(b.node);
                // The point in the box's own coordinates.
                let (mut x, mut y) = (x, y);
                if let Some(t) = style.and_then(|s| {
                    let ctx = s.length_ctx(frame.styles.root, viewport);
                    sprig_paint::transform_now(s, b.rect, &ctx, media, b.node)
                }) {
                    // A transform that flattens it leaves nothing to hit.
                    let Some(inv) = sprig_paint::vector::invert(&t) else {
                        continue;
                    };
                    [x, y] = sprig_paint::vector::apply(&inv, [x, y]);
                }
                // What its overflow clips is hit only inside its padding box, and a scroll container's content
                // where it's scrolled to.
                let clips = style.is_some_and(ComputedStyle::clips);
                if !clips || b.padding_box().contains(x, y) {
                    let (sx, sy) = media.scroll_offset(b.node);
                    if let Some(n) = search(frame, media, frame.layout.children(b), x + sx, y + sy, skip) {
                        return Some(n);
                    }
                }
                let Some(style) = style else {
                    continue;
                };
                if b.rect.contains(x, y)
                    && style.pointer_events != PointerEvents::None
                    && style.visibility == Visibility::Visible
                {
                    return Some(b.node);
                }
            }
            None
        }
        search(frame, &self.media, frame.layout.root(), x, y, skip)
    }

    /// How far scroll container `node` is scrolled, `(x, y)`: how far its content is moved left and up.
    pub fn scroll_offset(&self, node: NodeId) -> (f32, f32) {
        self.media.scroll_offset(node)
    }

    /// How far scroll container `node` can scroll in the live frame, `(x, y)`: how far its content reaches past
    /// its padding box, with its end padding, on each axis that scrolls. `None` when it isn't a scroll container
    /// (`overflow: scroll` or `auto`) in the live frame.
    pub fn scroll_range(&self, node: NodeId) -> Option<(f32, f32)> {
        let (frame, _) = self.current.as_ref()?;
        scroll_range_in(&frame.styles, &frame.layout, node)
    }

    /// [`Document::scroll_range`], kept until the next layout.
    fn kept_scroll_range(&mut self, node: NodeId) -> Option<(f32, f32)> {
        if let Some(&(_, r)) = self.scroll_ranges.iter().find(|(n, _)| *n == node) {
            return Some(r);
        }
        let r = self.scroll_range(node)?;
        self.scroll_ranges.push((node, r));
        Some(r)
    }

    /// Scrolls scroll container `node` to `offset`, kept within its range in the live frame. Returns whether
    /// it moved. The next update moves its content by rewriting one transform.
    pub fn scroll_to(&mut self, node: NodeId, offset: (f32, f32)) -> bool {
        let Some((w, h)) = self.kept_scroll_range(node) else {
            return false;
        };
        let to = (offset.0.clamp(0.0, w), offset.1.clamp(0.0, h));
        if to == self.media.scroll_offset(node) {
            return false;
        }
        if to == (0.0, 0.0) {
            self.media.scroll.remove(&node);
        } else {
            self.media.scroll.insert(node, to);
        }
        if !self.scrolled.contains(&node) {
            self.scrolled.push(node);
        }
        true
    }

    /// Moves element `node`'s box by `offset`, `(x, y)` in pixels, through a translate before its `transform`,
    /// as CSS's `translate` property does; `None` takes it away. Nothing is restyled or laid out: the next update
    /// repaints the box alone, and hit testing follows it. What places or animates many boxes every frame (a
    /// virtual list's rows, a dragged item) moves them this way. Returns whether it moved.
    pub fn set_translate(&mut self, node: NodeId, offset: Option<(f32, f32)>) -> bool {
        self.set_offset(node, offset.map(|(x, y)| Translate::px(x, y)))
    }

    /// Moves element `node`'s box as [`Document::set_translate`] does, by pixels and percentages of its own size
    /// ([`Translate`]): what CSS's `translate: 40% 0` would, without the style text, its parsing or a restyle. A
    /// slider's fill or a progress bar's moves this way each time its value changes. Returns whether it moved.
    pub fn set_offset(&mut self, node: NodeId, offset: Option<Translate>) -> bool {
        if self.tree.element(node).is_none() || self.media.translate.get(&node).copied() == offset {
            return false;
        }
        match offset {
            Some(o) => self.media.translate.insert(node, o),
            None => self.media.translate.remove(&node),
        };
        // Each node once: the list is sorted and deduplicated as the update takes it.
        self.translated.push(node);
        true
    }

    /// How far [`Document::set_translate`] moved element `node`, in pixels, if it did (not counting the
    /// percentages [`Document::set_offset`] can add: see [`Document::offset`]).
    pub fn translate(&self, node: NodeId) -> Option<(f32, f32)> {
        self.media.translate.get(&node).map(|t| (t.x, t.y))
    }

    /// How far [`Document::set_offset`] or [`Document::set_translate`] moved element `node`, if they did.
    pub fn offset(&self, node: NodeId) -> Option<Translate> {
        self.media.translate.get(&node).copied()
    }

    /// Scrolls scroll container `node` by `delta`, as [`Document::scroll_to`] does.
    pub fn scroll_by(&mut self, node: NodeId, delta: (f32, f32)) -> bool {
        let (x, y) = self.media.scroll_offset(node);
        self.scroll_to(node, (x + delta.0, y + delta.1))
    }

    /// The innermost scroll container at a point of the live frame that can scroll some way by `delta`: what a
    /// wheel there scrolls. `None` when none can, and the page scrolls instead.
    pub fn scroller_at(&mut self, x: f32, y: f32, delta: (f32, f32)) -> Option<NodeId> {
        let at = self.hit_test(x, y);
        self.scroller_from(at, delta)
    }

    /// The innermost scroll container from `node` out that can scroll some way by `delta`.
    pub(crate) fn scroller_from(&mut self, node: Option<NodeId>, delta: (f32, f32)) -> Option<NodeId> {
        let mut at = node;
        while let Some(n) = at {
            if let Some((w, h)) = self.kept_scroll_range(n) {
                let (sx, sy) = self.media.scroll_offset(n);
                let moves = |d: f32, s: f32, range: f32| (d < 0.0 && s > 0.0) || (d > 0.0 && s < range);
                if moves(delta.0, sx, w) || moves(delta.1, sy, h) {
                    return Some(n);
                }
            }
            at = self.tree.node(n).parent();
        }
        None
    }

    /// Records that `node` must be restyled at the next update, with its whole subtree when selectors test any
    /// of `features` from an ancestor's position.
    fn restyle_from(&mut self, node: NodeId, features: &[Feature]) {
        let deep = self
            .index
            .as_ref()
            .is_some_and(|i| features.iter().any(|&f| i.affects_descendants(f)));
        match self.restyle_at.get(&node) {
            Some(&at) => self.restyle[at as usize].deep |= deep,
            None => {
                self.restyle_at.insert(node, self.restyle.len() as u32);
                self.restyle.push(RestyleRoot { node, deep });
            }
        }
    }

    /// Computes styles, lays out and paints, from scratch.
    /// Runs the whole pipeline. `live` keeps its layout tree for updates; otherwise it's built aside.
    fn run(&mut self, viewport: Viewport, live: bool) -> (Frame, PaintIndex) {
        if live {
            self.restructured = false;
            self.splices.clear();
        }
        self.restyle.clear();
        self.restyle_at.clear();
        self.texts_changed.clear();
        self.svgs_changed.clear();
        let sheets = &self.sheets;
        let index = self.index.get_or_insert_with(|| RuleIndex::new(sheets));
        let mut diagnostics = Vec::new();
        let styles = sprig_style::compute(
            CascadeInput {
                tree: &self.tree,
                atoms: &mut self.atoms,
                sheets,
                index,
                source: self.page,
                viewport: (viewport.width, viewport.height),
            },
            &mut diagnostics,
        );
        let mut styles = styles;
        styles
            .natural_sizes
            .extend(self.media.images.iter().map(|(&n, image)| (n, natural_size(image))));
        if live {
            self.scrolled.clear();
            self.translated.clear();
            self.repainted.clear();
            self.scroll_ranges.clear();
        }
        let mut aside = Layouter::default();
        let layouter = if live { &mut self.layouter } else { &mut aside };
        let layout = layouter.layout(&self.tree, &self.atoms, &styles, &mut self.engine, viewport, None);
        // Every element's animations, those already running going on as they were (a transform's percentages of
        // the boxes just laid out).
        if live {
            let tree = &self.tree;
            let mut nodes: Vec<NodeId> = tree
                .descendants(tree.root())
                .filter(|&n| styles.get(n).is_some())
                .collect();
            nodes.extend(
                self.media
                    .tracks
                    .iter()
                    .filter(|t| t.animation.is_some())
                    .map(|t| t.node),
            );
            nodes.sort_unstable();
            nodes.dedup();
            let cx = animate::Ctx {
                styles: &styles,
                sheets: &self.sheets,
                tree,
                viewport: (viewport.width, viewport.height),
                layout: &layout,
            };
            self.animating
                .sync(&mut self.media, &cx, nodes.into_iter(), &mut Vec::new());
        }
        if live {
            clamp_scrolls(
                &styles,
                &layout,
                &mut self.media,
                &mut Vec::new(),
                &mut self.scroll_ranges,
                &mut self.extents,
                true,
                None,
            );
            self.extents_stale = false;
        }
        // Selected text is highlighted; aside, afresh, the live highlights kept.
        let mut lit = Vec::new();
        select::highlights(&self.selections, &layout, &styles, &mut lit, &mut Vec::new());
        let kept_lit = if live {
            self.selections.stale = false;
            self.media.highlights = lit;
            None
        } else {
            Some(std::mem::replace(&mut self.media.highlights, lit))
        };
        // Aside, the scrollbars show ranges measured afresh, the live ones kept.
        let kept = (!live).then(|| {
            let fresh = layout
                .boxes
                .iter()
                .filter(|b| styles.get(b.node).is_some_and(sprig_paint::scrolls))
                .filter_map(|b| {
                    let r = scroll_range_in(&styles, &layout, b.node)?;
                    (r.0 > 0.0 || r.1 > 0.0).then_some((b.node, r))
                })
                .collect();
            std::mem::replace(&mut self.media.scroll_range, fresh)
        });
        let (display_list, paint_index) = sprig_paint::build_indexed(
            &self.tree,
            &self.atoms,
            &styles,
            &layout,
            &mut self.engine,
            (viewport.width, viewport.height),
            &self.media,
        );
        if let Some(kept) = kept {
            self.media.scroll_range = kept;
        }
        if let Some(kept) = kept_lit {
            self.media.highlights = kept;
        }
        let frame = Frame {
            viewport,
            styles,
            layout,
            display_list,
            diagnostics,
        };
        (frame, paint_index)
    }

    /// Draws a frame with the CPU reference renderer at `scale` device pixels per CSS pixel.
    pub fn render(&mut self, frame: &Frame, scale: f32) -> Image {
        if scale == 1.0 {
            sprig_paint::cpu::render(&frame.display_list, &mut self.engine)
        } else {
            sprig_paint::cpu::render(&frame.display_list.scaled(scale), &mut self.engine)
        }
    }

    /// The laid-out tree as indented text: one line per box or text run, with its border box.
    pub fn dump(&self, frame: &Frame) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "page {}x{}", num(frame.layout.size.0), num(frame.layout.size.1));
        for &item in frame.layout.root() {
            self.dump_item(frame, item, 1, &mut out);
        }
        out
    }

    fn dump_item(&self, frame: &Frame, item: Item, depth: usize, out: &mut String) {
        let pad = "  ".repeat(depth);
        match item {
            Item::Box(i) => {
                let b = &frame.layout.boxes[i];
                let r = b.rect;
                let _ = writeln!(
                    out,
                    "{pad}{} {},{} {}x{}",
                    self.selector(b.node),
                    num(r.x),
                    num(r.y),
                    num(r.w),
                    num(r.h)
                );
                for &c in frame.layout.children(b) {
                    self.dump_item(frame, c, depth + 1, out);
                }
            }
            Item::Text(i) => {
                let t = &frame.layout.texts[i];
                let r = t.rect;
                let lines = t.paragraph.lines.len();
                let _ = writeln!(
                    out,
                    "{pad}{:?} {},{} {}x{} ({lines} line{})",
                    clip(&t.content.text, 60),
                    num(r.x),
                    num(r.y),
                    num(r.w),
                    num(r.h),
                    if lines == 1 { "" } else { "s" }
                );
            }
        }
    }

    /// The laid-out tree as JSON: `{page: [w, h], boxes: [...]}`, each box `{tag, id, classes, rect,
    /// children}` and each text `{text, rect, lines}`.
    pub fn dump_json(&self, frame: &Frame) -> String {
        let mut out = String::new();
        let _ = write!(
            out,
            "{{\"page\":[{},{}],\"boxes\":[",
            json::number(frame.layout.size.0),
            json::number(frame.layout.size.1)
        );
        for (k, &item) in frame.layout.root().iter().enumerate() {
            if k > 0 {
                out.push(',');
            }
            self.json_item(frame, item, &mut out);
        }
        out.push_str("]}");
        out
    }

    fn json_item(&self, frame: &Frame, item: Item, out: &mut String) {
        let rect = |r: Rect| {
            format!(
                "[{},{},{},{}]",
                json::number(r.x),
                json::number(r.y),
                json::number(r.w),
                json::number(r.h)
            )
        };
        match item {
            Item::Box(i) => {
                let b = &frame.layout.boxes[i];
                let e = self.tree.element(b.node);
                let tag = e.map_or("", |e| self.atoms.name(e.tag));
                let id = e
                    .and_then(|e| e.id)
                    .map_or("null".into(), |a| json::string(self.atoms.name(a)));
                let classes: Vec<String> = e
                    .map(|e| e.classes.iter().map(|&c| json::string(self.atoms.name(c))).collect())
                    .unwrap_or_default();
                let _ = write!(
                    out,
                    "{{\"tag\":{},\"id\":{id},\"classes\":[{}],\"rect\":{},\"children\":[",
                    json::string(tag),
                    classes.join(","),
                    rect(b.rect)
                );
                for (k, &c) in frame.layout.children(b).iter().enumerate() {
                    if k > 0 {
                        out.push(',');
                    }
                    self.json_item(frame, c, out);
                }
                out.push_str("]}");
            }
            Item::Text(i) => {
                let t = &frame.layout.texts[i];
                let _ = write!(
                    out,
                    "{{\"text\":{},\"rect\":{},\"lines\":{}}}",
                    json::string(&t.content.text),
                    rect(t.rect),
                    t.paragraph.lines.len()
                );
            }
        }
    }

    /// `tag#id.class` for an element.
    pub fn selector(&self, node: NodeId) -> String {
        match &self.tree.node(node).kind {
            NodeKind::Element(e) => {
                let mut s = self.atoms.name(e.tag).to_string();
                if let Some(id) = e.id {
                    s.push('#');
                    s.push_str(self.atoms.name(id));
                }
                for &c in &e.classes {
                    s.push('.');
                    s.push_str(self.atoms.name(c));
                }
                s
            }
            NodeKind::Text(_) => "#text".into(),
            NodeKind::Document => "#document".into(),
        }
    }
}

/// Sets or removes an attribute's value, keeping its place.
fn set_attr_value(e: &mut sprig_dom::Element, name: Atom, value: Option<&str>) {
    let at = e.attrs.iter().position(|a| a.name == name);
    match (at, value) {
        (Some(i), Some(v)) => e.attrs[i].value.set(v),
        (Some(i), None) => {
            e.attrs.remove(i);
        }
        (None, Some(v)) => e.attrs.push(Attr {
            name,
            value: v.into(),
            value_span: Span::default(),
        }),
        (None, None) => {}
    }
}

fn num(v: f32) -> String {
    let r = (v * 100.0).round() / 100.0;
    if r == r.trunc() {
        format!("{}", r as i64)
    } else {
        format!("{r}")
    }
}

fn clip(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut t: String = s.chars().take(max - 1).collect();
        t.push('…');
        t
    }
}

/// The outermost `svg` that `node` is or is in, whose box draws it.
fn svg_root(tree: &Tree, atoms: &Atoms, node: NodeId) -> Option<NodeId> {
    let svg = atoms.svg()?;
    outermost_svg(tree, svg, node)
}

fn outermost_svg(tree: &Tree, svg: Atom, node: NodeId) -> Option<NodeId> {
    std::iter::once(node)
        .chain(tree.ancestors(node))
        .filter(|&n| tree.element(n).is_some_and(|e| e.tag == svg))
        .last()
}

/// Adds to `out` [`svg_root`] of each of `nodes`. Nodes in document order (as a restyle lists them) cost one step
/// each: `path` keeps the last node's ancestors, each with its svg root.
fn svg_roots(
    tree: &Tree,
    svg: Atom,
    nodes: &[NodeId],
    path: &mut Vec<(NodeId, Option<NodeId>)>,
    out: &mut Vec<NodeId>,
) {
    path.clear();
    for &n in nodes {
        let is_svg = tree.element(n).is_some_and(|e| e.tag == svg);
        let root = match tree.get(n).and_then(|node| node.parent()) {
            Some(parent) => {
                while path.last().is_some_and(|&(p, _)| p != parent) {
                    path.pop();
                }
                let above = match path.last() {
                    Some(&(_, r)) => r,
                    None => {
                        let r = outermost_svg(tree, svg, parent);
                        path.push((parent, r));
                        r
                    }
                };
                above.or(is_svg.then_some(n))
            }
            None => {
                path.clear();
                is_svg.then_some(n)
            }
        };
        path.push((n, root));
        out.extend(root);
    }
}

/// Adds to `nodes` the boxes whose geometry changed from `old` to `new`, and to `texts` the texts whose layout
/// did, when the two have the same shape: the same boxes and texts in the same order, styled by the same
/// elements, so a display list built from `old` can be patched. Returns `false` when the shape changed, or when
/// so much moved that building the list again is cheaper.
fn layout_moves(
    old: &LayoutResult,
    new: &LayoutResult,
    paint: &PaintIndex,
    nodes: &mut Vec<NodeId>,
    texts: &mut Vec<usize>,
) -> bool {
    if old.root() != new.root() || old.boxes.len() != new.boxes.len() || old.texts.len() != new.texts.len() {
        return false;
    }
    let budget = (new.boxes.len() + new.texts.len()) / 2;
    let mut moved = 0;
    for (i, (a, b)) in old.boxes.iter().zip(&new.boxes).enumerate() {
        if a.node != b.node || old.children(a) != new.children(b) {
            return false;
        }
        // Drawn in a group that moved with it, a box that moved is drawn the same.
        if paint.box_moved(old, new, i) {
            nodes.push(b.node);
            moved += 1;
        }
    }
    for (i, (a, b)) in old.texts.iter().zip(&new.texts).enumerate() {
        if a.owner != b.owner {
            return false;
        }
        let same_content = sprig_layout::Held::ptr_eq(&a.content, &b.content);
        // Another content, styled by the same nodes; one lent on to another text isn't known.
        if !same_content && !a.content.get().is_some_and(|x| sprig_layout::same_nodes(x, &b.content)) {
            return false;
        }
        if !same_content || paint.text_moved(old, new, i) {
            texts.push(i);
            moved += 1;
        }
    }
    moved <= budget
}

/// Starts, turns and stops transitions after a restyle (`from`, each changed element's animatable values before
/// it, taken), and ends those whose time is up, pushing to `repaint` the elements whose drawing that changes.
/// `restyled` says whether styles changed, so tracks are checked against them. A transform's lengths are resolved
/// against the box `layout` has for its element (the one drawn until now). Returns whether any did.
fn transition(
    media: &mut Media,
    styles: &Styles,
    layout: &LayoutResult,
    viewport: (f32, f32),
    from: &mut Vec<(NodeId, AnimatedValues)>,
    restyled: bool,
    repaint: &mut Vec<NodeId>,
) -> bool {
    let time = media.time;
    let before = repaint.len();
    let size = |node: NodeId| {
        layout
            .box_index(node)
            .map_or((0.0, 0.0), |i| (layout.boxes[i].rect.w, layout.boxes[i].rect.h))
    };
    for (node, was) in from.drain(..) {
        let Some(style) = styles.get(node) else { continue };
        ramp_inputs(
            media,
            style,
            node,
            &was,
            &style.length_ctx(styles.root, viewport),
            repaint,
        );
        let now = AnimatedValues::of(style);
        for p in Animatable::ALL {
            let running = media.track(node, p);
            // A keyframe animation of the property is drawn over any transition of it.
            if running.is_some_and(|k| media.tracks[k].animation.is_some()) {
                continue;
            }
            let old = running.map(|k| &media.tracks[k]);
            // The ends, from where it is (a running transition's value now, or the value before), and whether a
            // running one is going back to where it started.
            let ends = match (was.get(p), now.get(p)) {
                (Some(a), Some(b)) => {
                    if a == b {
                        continue;
                    }
                    let start = old.map_or(a, |t| t.at(time));
                    (start != b).then(|| (start, b, old.is_some_and(|t| t.from == b)))
                }
                _ => {
                    if was.transform == now.transform {
                        continue;
                    }
                    let ctx = style.length_ctx(styles.root, viewport);
                    let to = Ops::of(&now.transform, size(node), &ctx);
                    let start = match old.map(|t| t.at(time)) {
                        Some(AnimatedValue::Transform(v)) => Ops::from_value(&v),
                        _ => Ops::of(&was.transform, size(node), &ctx),
                    };
                    let (a, b) = transform_pair(&start, &to);
                    let back = old.is_some_and(
                        |t| matches!(t.from, AnimatedValue::Transform(f) if same_matrix(&f.matrix(), &to.matrix())),
                    );
                    (a != b).then_some((AnimatedValue::Transform(a), AnimatedValue::Transform(b), back))
                }
            };
            let timing = style.transitions.as_ref().and_then(|t| t.of(p));
            let track = timing.zip(ends).map(|(tm, (start, to, back))| {
                // Going back to where a running transition started takes as long as it took to get here (CSS's
                // reversing shortening).
                let factor = match old {
                    Some(t) if back && time >= t.start => t.progress(time).clamp(0.0, 1.0),
                    _ => 1.0,
                };
                let delay = if tm.delay < 0.0 { tm.delay * factor } else { tm.delay };
                Track {
                    node,
                    property: p,
                    from: start,
                    to,
                    start: time + f64::from(delay),
                    duration: tm.duration * factor,
                    easing: tm.easing,
                    pivot: [0.0; 4],
                    scale: 1.0,
                    animation: None,
                }
            });
            match (running, track) {
                (Some(k), Some(t)) => media.tracks[k] = t,
                (None, Some(t)) => {
                    let at = media.tracks.partition_point(|x| (x.node, x.property) < (node, p));
                    media.tracks.insert(at, t);
                }
                (Some(k), None) => {
                    media.tracks.remove(k);
                }
                (None, None) => continue,
            }
            repaint.push(node);
        }
    }
    // Over, or no longer what the element's style says (its style changed without a transition of it, it no
    // longer transitions the property, or it's no longer drawn): the style's value is drawn from now on.
    // Keyframe animations are kept up to date by `animate::sync`.
    media.tracks.retain(|t| {
        let stays = t.animation.is_some()
            || time < t.end()
                && (!restyled
                    || styles.get(t.node).is_some_and(|s| {
                        let target = match AnimatedValues::of(s).get(t.property) {
                            Some(v) => v == t.to,
                            None => match t.to {
                                AnimatedValue::Transform(to) => {
                                    let ctx = s.length_ctx(styles.root, viewport);
                                    same_matrix(&Ops::of(&s.transform, size(t.node), &ctx).matrix(), &to.matrix())
                                }
                                _ => false,
                            },
                        };
                        target && s.transitions.as_ref().is_some_and(|tr| tr.of(t.property).is_some())
                    }));
        if !stays {
            repaint.push(t.node);
        }
        stays
    });
    // The same of effects' inputs.
    let effects = media.effects.clone();
    media.ramps.retain(|r| {
        let stays = time < r.ramp.end()
            && (!restyled
                || styles.get(r.node).is_some_and(|s| {
                    let ctx = s.length_ctx(styles.root, viewport);
                    input_target(&effects, s, &r.property, &ctx) == Some(r.to)
                        && s.transitions
                            .as_ref()
                            .is_some_and(|tr| tr.of_custom(&r.property).is_some())
                }));
        if !stays {
            repaint.push(r.node);
        }
        stays
    });
    repaint.len() > before
}

/// Starts, turns and stops transitions of the inputs of `node`'s effects after a restyle: those whose custom
/// properties changed from `was` to what `style` has now, read as their params' kinds (lengths with `ctx`).
fn ramp_inputs(
    media: &mut Media,
    style: &ComputedStyle,
    node: NodeId,
    was: &AnimatedValues,
    ctx: &sprig_style::values::LengthCtx,
    repaint: &mut Vec<NodeId>,
) {
    if Arc::ptr_eq(&was.custom, &style.custom) || media.effects.is_empty() {
        return;
    }
    let Some(names) = &style.effect else { return };
    let effects = media.effects.clone();
    let time = media.time;
    for name in names.iter() {
        let Some(e) = effects.get(name) else { continue };
        for (i, param) in e.params().iter().enumerate() {
            let property = e.property(i);
            let before = was
                .custom
                .iter()
                .rev()
                .find(|(n, _)| &**n == property)
                .map(|(_, v)| &**v);
            let after = style.custom_property(property);
            if before == after {
                continue;
            }
            let value = |text: Option<&str>| {
                text.and_then(|t| param.parse(t, ctx, style.color))
                    .unwrap_or(param.default)
            };
            let to = value(after);
            let running = media.ramp(node, property);
            let old = running.map(|k| &media.ramps[k]);
            // From where it is: a running transition's value now, or the value before.
            let start = old.map_or_else(|| value(before), |r| r.ramp.at(r.to, time));
            let timing = style.transitions.as_ref().and_then(|t| t.of_custom(property));
            let ramp = timing.filter(|_| start != to).map(|tm| {
                // Going back to where a running transition started takes as long as it took to get here.
                let factor = match old {
                    Some(r) if r.ramp.from == to && time >= r.ramp.start => r.ramp.progress(time).clamp(0.0, 1.0),
                    _ => 1.0,
                };
                let delay = if tm.delay < 0.0 { tm.delay * factor } else { tm.delay };
                ParamRamp {
                    node,
                    property: Arc::from(property),
                    to,
                    ramp: sprig_fx::effect::Ramp {
                        from: start,
                        start: time + f64::from(delay),
                        duration: tm.duration * factor,
                        easing: tm.easing,
                    },
                }
            });
            match (running, ramp) {
                (Some(k), Some(r)) => media.ramps[k] = r,
                (None, Some(r)) => {
                    let at = media
                        .ramps
                        .partition_point(|x| (x.node, &*x.property) < (node, property));
                    media.ramps.insert(at, r);
                }
                (Some(k), None) => {
                    media.ramps.remove(k);
                }
                (None, None) => continue,
            }
            repaint.push(node);
        }
    }
}

/// The value custom property `property` gives the input of one of `style`'s effects that reads it, or that
/// input's default where it's unset: `None` if none of its effects reads it.
fn input_target(
    effects: &sprig_fx::effect::Effects,
    style: &ComputedStyle,
    property: &str,
    ctx: &sprig_style::values::LengthCtx,
) -> Option<sprig_fx::effect::Value> {
    let names = style.effect.as_ref()?;
    names.iter().filter_map(|n| effects.get(n)).find_map(|e| {
        let i = (0..e.params().len()).find(|&i| e.property(i) == property)?;
        let param = &e.params()[i];
        Some(
            style
                .custom_property(property)
                .and_then(|t| param.parse(t, ctx, style.color))
                .unwrap_or(param.default),
        )
    })
}

/// Whether two transforms are the same but for rounding.
fn same_matrix(a: &[f32; 6], b: &[f32; 6]) -> bool {
    a.iter()
        .zip(b)
        .all(|(x, y)| (x - y).abs() <= 1e-4 * x.abs().max(y.abs()).max(1.0))
}

// A document runs on a thread of its own (a window's page thread): whatever it holds has to let it move there.
const _: () = {
    const fn send<T: Send>() {}
    send::<Document>();
};

#[cfg(test)]
mod tests {
    use super::*;

    fn viewport() -> Viewport {
        Viewport {
            width: 800.0,
            height: 600.0,
            auto_height: true,
        }
    }

    /// A keyframe animation's moves are drawn at the scale the page is, as a still transform's are.
    #[test]
    fn keyframe_moves_scale_with_the_page() {
        let page = |rule: &str| {
            format!(
                "<html><head><style>body {{ margin: 0; background: white }} @keyframes go {{ from {{ transform: \
                 translate(40px, 10px) rotate(30deg) }} to {{ transform: translate(40px, 10px) rotate(30deg) }} }} \
                 div {{ width: 20px; height: 10px; background: #36c; {rule} }}</style></head><body><div></div>\
                 </body></html>"
            )
        };
        let draw = |rule: &str| {
            let mut doc = Document::from_html("moves.html", &page(rule));
            let viewport = Viewport {
                width: 120.0,
                height: 60.0,
                auto_height: false,
            };
            doc.set_time(0.3);
            doc.update(viewport);
            let frame = doc.current().unwrap().clone();
            doc.render(&frame, 2.0).pixels
        };
        let still = draw("transform: translate(40px, 10px) rotate(30deg)");
        assert!(
            draw("animation: go 1s linear infinite") == still,
            "an animation's moves at 2x"
        );
    }

    /// A registered effect draws from the custom properties its element has now, set live as any style is; the
    /// CPU renderer that redraws only what changed draws each frame as a fresh render does; and one taken away
    /// draws nothing.
    #[test]
    fn registered_effects_draw_from_custom_properties_set_live() {
        let html = r#"<html><head><style>body { margin: 0; background: black }
            #z { width: 40px; height: 20px; margin: 12px; effect: lightning }</style></head>
            <body><div id="z"></div></body></html>"#;
        let vp = Viewport {
            width: 100.0,
            height: 60.0,
            auto_height: false,
        };
        let mut doc = Document::from_html("fx.html", html);
        let draw = |doc: &mut Document| {
            doc.update(vp);
            let frame = doc.current().unwrap().clone();
            doc.render(&frame, 1.0).pixels
        };
        let plain = draw(&mut doc);
        assert!(!doc.is_animating(), "no effect registered: nothing drawn");
        doc.register_effect("lightning", sprig_fx::lightning::Lightning::default());
        let lit = draw(&mut doc);
        assert!(lit != plain, "the effect drew");
        assert!(doc.is_animating());
        let z = doc.element_by_id("z").unwrap();
        doc.set_attr(z, "style", Some("--lightning-brightness: 0"));
        assert!(draw(&mut doc) == plain, "a brightness of 0 draws nothing");
        doc.set_attr(z, "style", Some("--lightning-color: #f80; --lightning-strikes: 2"));
        let orange = draw(&mut doc);
        assert!(orange != plain && orange != lit, "drawn in its new inputs");
        let mut cpu = sprig_paint::cpu::Renderer::new();
        let mut last: Option<Vec<u8>> = None;
        for t in [0.0, 0.1, 0.25, 0.4] {
            doc.set_time(t);
            let damage = doc.update(vp);
            let frame = doc.current().unwrap().clone();
            let changed = match &damage {
                Damage::None => Some(&[][..]),
                Damage::Paint(ranges) => Some(ranges.as_slice()),
                _ => None,
            };
            let incremental = cpu
                .render(&frame.display_list, doc.engine_mut(), changed)
                .pixels
                .clone();
            assert!(
                incremental == doc.render(&frame, 1.0).pixels,
                "at {t}: as a fresh render"
            );
            assert!(last.as_ref() != Some(&incremental), "at {t}: a new frame");
            last = Some(incremental);
        }
        assert!(doc.unregister_effect("lightning"));
        assert!(draw(&mut doc) == plain, "taken away: nothing drawn");
        assert!(!doc.is_animating());
    }

    /// An effect's inputs transition as their params type them: a number eases from where it was, going back
    /// partway takes as long as it took to get there, it ends drawing the value the style has, and one without a
    /// transition (or set to the same) just changes. Mid-transition the CPU renderer that redraws only what
    /// changed draws each frame as a fresh render does.
    #[test]
    fn effect_inputs_transition() {
        let html = r#"<html><head><style>body { margin: 0; background: black }
            div { width: 40px; height: 20px; margin: 12px; effect: lightning }
            #z { transition: --lightning-brightness 1s linear, --lightning-color 1s linear }
            #z.on { --lightning-brightness: 3; --lightning-color: #f00 }
            #a { transition: all 1s linear } #a.on { --lightning-reach: 20px }
            #n.on { --lightning-brightness: 3 }</style></head>
            <body><div id="z"></div><div id="a"></div><div id="n"></div></body></html>"#;
        let vp = Viewport {
            width: 100.0,
            height: 140.0,
            auto_height: false,
        };
        let mut doc = Document::from_html("ramp.html", html);
        doc.register_effect("lightning", sprig_fx::lightning::Lightning::default());
        let (z, a, n) = (
            doc.element_by_id("z").unwrap(),
            doc.element_by_id("a").unwrap(),
            doc.element_by_id("n").unwrap(),
        );
        doc.update(vp);
        let call = |doc: &Document, node: NodeId| {
            let list = &doc.current().unwrap().display_list;
            list.cmds
                .iter()
                .find_map(|c| match c {
                    Cmd::Effect { node: m, call, .. } if *m == node => Some(call.clone()),
                    _ => None,
                })
                .expect("drawn")
        };
        let brightness =
            |doc: &Document, node: NodeId, t: f64| call(doc, node).with_inputs_at(t, |i| i.number("brightness"));
        let start = brightness(&doc, z, 0.0);
        for node in [z, a, n] {
            doc.set_class(node, "on", true);
        }
        doc.update(vp);
        let props = |doc: &Document| {
            let ramps = doc.media.ramps.iter();
            ramps.map(|r| (r.node, r.property.to_string())).collect::<Vec<_>>()
        };
        // In order of element and property.
        let expected: Vec<(NodeId, String)> = vec![
            (z, "--lightning-brightness".into()),
            (z, "--lightning-color".into()),
            (a, "--lightning-reach".into()),
        ];
        assert_eq!(props(&doc), expected);
        assert!((brightness(&doc, z, 0.5) - (start + 3.0) / 2.0).abs() < 1e-4, "halfway");
        assert_eq!(brightness(&doc, n, 0.5), 3.0, "no transition: at once");
        let red = call(&doc, z).with_inputs_at(1.0, |i| i.color("color"));
        assert_eq!(red, sprig_style::values::Color::rgba(1.0, 0.0, 0.0, 1.0));
        let wide = call(&doc, a);
        assert!(wide.reach >= 20.0, "reach covers where it's headed: {}", wide.reach);
        assert!(doc.is_animating());
        // Mid-way frames change nothing but the time, and draw as fresh ones do.
        let mut cpu = sprig_paint::cpu::Renderer::new();
        for t in [0.2, 0.35, 0.5] {
            doc.set_time(t);
            let damage = doc.update(vp);
            assert!(matches!(damage, Damage::None), "at {t}: {damage:?}");
            let frame = doc.current().unwrap().clone();
            let incremental = cpu
                .render(&frame.display_list, doc.engine_mut(), Some(&[]))
                .pixels
                .clone();
            assert!(
                incremental == doc.render(&frame, 1.0).pixels,
                "at {t}: as a fresh render"
            );
        }
        // Back from halfway: from where it is, in half the time.
        doc.set_class(z, "on", false);
        doc.update(vp);
        let back = &doc.media.ramps[doc.media.ramp(z, "--lightning-brightness").unwrap()];
        assert!((back.ramp.duration - 0.5).abs() < 1e-4, "{}", back.ramp.duration);
        use sprig_fx::effect::Value;
        assert!(matches!(back.ramp.from, Value::Number(v) if (v - (start + 3.0) / 2.0).abs() < 1e-4));
        assert_eq!(back.to, Value::Number(start));
        // Over: the style's values, and nothing left running.
        doc.set_time(1.6);
        doc.update(vp);
        assert!(doc.media.ramps.is_empty(), "{:?}", doc.media.ramps);
        assert!(call(&doc, z).ramps().is_empty() && call(&doc, a).ramps().is_empty());
        assert_eq!(brightness(&doc, z, 1.6), start);
        assert_eq!(call(&doc, a).with_inputs_at(1.6, |i| i.number("reach")), 20.0);
    }

    #[test]
    fn examples_check_clean() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|e| e == "html") {
                let mut doc = Document::open(&path).unwrap();
                let frame = doc.frame(viewport());
                let mut all = doc.diagnostics();
                all.extend(frame.diagnostics);
                assert!(all.is_empty(), "{}", doc.render_diagnostics(&all));
            }
        }
    }

    #[test]
    fn replacing_a_style_sheet_restyles() {
        let mut doc = Document::from_html("p.html", r#"<body><div id="a"></div></body>"#);
        doc.set_stylesheet("live.css", "#a { height: 10px }");
        let h = |doc: &mut Document| {
            let frame = doc.frame(viewport());
            let a = doc
                .tree()
                .descendants(doc.tree().root())
                .find(|&n| doc.selector(n) == "div#a")
                .unwrap();
            frame.layout.box_of(a).unwrap().rect.h
        };
        assert_eq!(h(&mut doc), 10.0);
        doc.set_stylesheet("live.css", "#a { height: 25px; colr: red }");
        assert_eq!(h(&mut doc), 25.0);
        let d = doc.diagnostics();
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].code, "unknown-property");
        assert_eq!(d[0].help.as_deref(), Some("did you mean `color`?"));
    }

    const LIVE: &str = r#"<html><head><style>
        body { margin: 0; font-size: 14px }
        .card { padding: 8px; background: #eee; border: 1px solid #ccc; border-radius: 4px }
        .card:hover { background: #ddf; border-color: #88f }
        .dark .title { color: white }
        .wide { width: 300px }
        .faded { opacity: 0.5 }
        .shadow { box-shadow: 0 2px 4px rgba(0,0,0,0.3) }
    </style></head><body>
        <div class="card" id="a"><p class="title" id="t">Hello <b id="b">there</b></p></div>
        <div class="card" id="c"><p id="p">Second</p></div>
    </body></html>"#;

    /// Applies a change, updates, and checks the live frame against one built from scratch.
    fn step(doc: &mut Document, change: impl FnOnce(&mut Document)) -> Damage {
        let before = doc.current().map(|f| f.display_list.clone());
        change(doc);
        let damage = doc.update(viewport());
        let live = doc.current().unwrap().display_list.clone();
        let fresh = doc.frame(viewport()).display_list;
        assert_eq!(live, fresh, "after {damage:?}");
        // A splice says everything that changed: the list before, spliced, is the list now.
        if let (Damage::Splice(edit), Some(mut spliced)) = (&damage, before) {
            spliced.splice_scaled(&live, edit, 1.0);
            assert_eq!(spliced, live, "after {damage:?}");
        }
        damage
    }

    /// A transition runs in the renderer, from the list's time: moving the clock paints nothing. Every step of
    /// one (starting, turning back, fading out, ending) draws as a fresh frame does.
    #[test]
    fn transitions_run_from_the_lists_time() {
        let html = r#"<html><head><style>
            body { margin: 0; font-size: 14px; color: #000000 }
            #a { width: 20px; height: 20px; background: #ff0000; transition: background-color 1s linear, opacity 1s linear, color 1s linear }
            #a.on { background: #0000ff; color: #ffffff }
            #a.gone { opacity: 0 }
            #b { width: 20px; height: 10px; border: 4px solid transparent; transition: border-color 2s 0.5s linear }
            #b.on { border-color: #00ff00 }
        </style></head><body><div id="a">x<span>y</span><i style="color: #00ff00">z</i></div><div id="b"></div></body></html>"#;
        let mut doc = Document::from_html("tr.html", html);
        doc.update(viewport());
        assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
        let (a, b) = (doc.element_by_id("a").unwrap(), doc.element_by_id("b").unwrap());
        let pixel = |doc: &mut Document, x, y| {
            let frame = doc.frame(viewport());
            doc.render(&frame, 1.0).pixel(x, y)
        };
        let props = |doc: &Document| doc.transitions().iter().map(|t| t.property).collect::<Vec<_>>();
        step(&mut doc, |d| _ = d.set_class(a, "on", true));
        assert_eq!(props(&doc), [Animatable::Color, Animatable::BackgroundColor]);
        // The background's fill, and the runs of x and y (z sets its own color).
        let list = &doc.current().unwrap().display_list;
        assert_eq!(list.animated.len(), 3, "{:?}", list.animated);
        assert_eq!(pixel(&mut doc, 18, 18), [255, 0, 0, 255]);
        assert_eq!(step(&mut doc, |d| d.set_time(0.5)), Damage::None);
        let mid = pixel(&mut doc, 18, 18);
        assert!(
            mid[0].abs_diff(128) <= 1 && mid[2].abs_diff(128) <= 1 && mid[1] == 0,
            "{mid:?}"
        );
        // Turning back halfway takes as long as it took to get there.
        step(&mut doc, |d| _ = d.set_class(a, "on", false));
        let bg = &doc.transitions()[1];
        assert_eq!((bg.duration, bg.start), (0.5, 0.5));
        // Fading out keeps the box painted, in a layer, until the fade is over.
        step(&mut doc, |d| _ = d.set_class(a, "gone", true));
        step(&mut doc, |d| d.set_time(0.75));
        assert!(pixel(&mut doc, 18, 18)[1] > 0);
        step(&mut doc, |d| d.set_time(1.6));
        assert!(doc.transitions().is_empty() && !doc.is_animating());
        assert_eq!(pixel(&mut doc, 18, 18), [255, 255, 255, 255]);
        // A delayed border, from transparent, from 2.1s: drawn while it runs.
        step(&mut doc, |d| _ = d.set_class(b, "on", true));
        step(&mut doc, |d| d.set_time(2.0));
        assert_eq!(pixel(&mut doc, 1, 21), [255, 255, 255, 255]);
        step(&mut doc, |d| d.set_time(3.1));
        let half = pixel(&mut doc, 1, 21);
        assert!(half[1] > 255 - 140 && half[0] < 140, "{half:?}");
        step(&mut doc, |d| d.set_time(4.2));
        assert!(doc.transitions().is_empty());
        assert_eq!(pixel(&mut doc, 1, 21), [0, 255, 0, 255]);
        // A change without a transition of it stops one at once.
        step(&mut doc, |d| _ = d.set_class(a, "gone", false));
        step(&mut doc, |d| _ = d.set_class(b, "on", false));
        assert_eq!(props(&doc), [Animatable::Opacity, Animatable::BorderColor]);
        step(&mut doc, |d| _ = d.set_attr(b, "style", Some("transition: none")));
        assert_eq!(props(&doc), [Animatable::Opacity]);
    }

    /// A keyframe animation runs in the renderer, from the list's time: moving the clock paints nothing. It starts
    /// when its name is set, keeps its start through restyles that still name it, ends without starting again,
    /// holds where it was while paused, is drawn over a transition of its property, and stops when its name goes.
    /// Every step draws as a fresh frame does.
    /// With the event log on, each update reports where the page's animations got to since the last: each
    /// animation once, however many properties it animates.
    #[test]
    fn animation_events_report_where_animations_got_to() {
        use crate::{AnimationEvent, AnimationEventKind::*, FocusFrom};
        let html = r#"<html><head><style>
            body { margin: 0 }
            @keyframes pulse { to { opacity: 0.5; background-color: #ff0000 } }
            @keyframes fade { to { opacity: 0 } }
            div { width: 20px; height: 20px; background: #0000ff }
            #a.on { animation: pulse 1s linear 0.5s 3 }
            #b.on { animation: fade 1s linear infinite }
            #c.on { animation: fade 1s linear -0.25s forwards }
            #d.on { animation: pulse 2s linear infinite }
            #d.other { animation: fade 2s linear infinite }
        </style></head><body><div id="a"></div><div id="b"></div><div id="c"></div><div id="d"></div>
        <input id="f"></body></html>"#;
        let mut doc = Document::from_html("events.html", html);
        let id = |doc: &Document, s| doc.element_by_id(s).unwrap();
        let (a, b, c, d) = (id(&doc, "a"), id(&doc, "b"), id(&doc, "c"), id(&doc, "d"));
        doc.update(viewport());
        assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
        let drain = |doc: &mut Document| {
            let out = doc.animation_events().iter();
            out.map(|e| (e.node, e.kind, e.elapsed)).collect::<Vec<_>>()
        };

        // #d plays from before the log is on: it's taken as it is, its start unreported, but its next
        // iteration is; then it's cancelled when its style names another animation in its place, and that
        // one when its style names none.
        step(&mut doc, |d_| _ = d_.set_class(d, "on", true));
        step(&mut doc, |d_| d_.set_time(0.5));
        doc.set_event_log(true);
        assert!(drain(&mut doc).is_empty());
        step(&mut doc, |d_| d_.set_time(2.25));
        assert_eq!(drain(&mut doc), [(d, Iteration, 2.0)]);
        step(&mut doc, |d_| _ = d_.set_class(d, "other", true));
        let out = doc.animation_events();
        assert_eq!(out.len(), 2, "{out:?}");
        assert!(out.contains(&AnimationEvent {
            node: d,
            name: "pulse".into(),
            kind: Cancel,
            elapsed: 2.25
        }));
        assert!(out.contains(&AnimationEvent {
            node: d,
            name: "fade".into(),
            kind: Start,
            elapsed: 0.0
        }));
        step(&mut doc, |d_| d_.set_time(3.0));
        step(&mut doc, |d_| {
            d_.set_class(d, "on", false);
            d_.set_class(d, "other", false);
        });
        assert_eq!(drain(&mut doc), [(d, Cancel, 0.75)]);

        // #a waits out its delay, then starts, and each iteration after the first is reported once.
        step(&mut doc, |d_| _ = d_.set_class(a, "on", true));
        assert!(drain(&mut doc).is_empty(), "in its delay");
        step(&mut doc, |d_| d_.set_time(3.6));
        assert_eq!(drain(&mut doc), [(a, Start, 0.0)]);
        step(&mut doc, |d_| d_.set_time(3.9));
        assert!(drain(&mut doc).is_empty());
        step(&mut doc, |d_| d_.set_time(4.6));
        assert_eq!(drain(&mut doc), [(a, Iteration, 1.0)]);
        step(&mut doc, |d_| d_.set_time(5.6));
        assert_eq!(drain(&mut doc), [(a, Iteration, 2.0)]);
        step(&mut doc, |d_| d_.set_time(7.0));
        assert_eq!(drain(&mut doc), [(a, End, 3.0)]);
        step(&mut doc, |d_| d_.set_time(8.0));
        assert!(drain(&mut doc).is_empty(), "ended once");

        // #c starts a quarter in, with a negative delay, and ends held where it ended, reported once.
        step(&mut doc, |d_| _ = d_.set_class(c, "on", true));
        assert_eq!(drain(&mut doc), [(c, Start, 0.25)]);
        step(&mut doc, |d_| d_.set_time(9.0));
        assert_eq!(drain(&mut doc), [(c, End, 1.0)]);
        step(&mut doc, |d_| d_.set_time(10.0));
        assert!(drain(&mut doc).is_empty(), "held, not ended again");

        // #b is cancelled when its style stops naming it.
        step(&mut doc, |d_| _ = d_.set_class(b, "on", true));
        assert_eq!(drain(&mut doc), [(b, Start, 0.0)]);
        step(&mut doc, |d_| d_.set_time(10.5));
        step(&mut doc, |d_| _ = d_.set_class(b, "on", false));
        assert_eq!(drain(&mut doc), [(b, Cancel, 0.5)]);

        // The caret's blink is the user agent's, and reports nothing.
        let f = id(&doc, "f");
        step(&mut doc, |d_| _ = d_.focus(User::FIRST, Some(f), FocusFrom::Keyboard));
        step(&mut doc, |d_| d_.set_time(12.0));
        step(&mut doc, |d_| d_.set_time(14.3));
        assert!(drain(&mut doc).is_empty());

        // Off, nothing is kept.
        doc.set_event_log(false);
        step(&mut doc, |d_| d_.set_time(20.0));
        assert!(drain(&mut doc).is_empty());
    }

    #[test]
    fn keyframe_animations_run_from_the_lists_time() {
        let html = r#"<html><head><style>
            body { margin: 0 }
            @keyframes glow { from { background-color: #000000 } 50% { background-color: #ff0000 } to { background-color: #000000 } }
            @keyframes fade { to { opacity: 0 } }
            #a { width: 20px; height: 20px; background: #0000ff; transition: background-color 1s linear }
            #a.on { animation: glow 1s linear }
            #a.held { animation-play-state: paused }
            #a.tint { color: #00ff00 }
            #b { width: 20px; height: 20px; background: #00ff00; animation: fade 2s linear infinite alternate }
        </style></head><body><div id="a"></div><div id="b"></div></body></html>"#;
        let mut doc = Document::from_html("kf.html", html);
        doc.update(viewport());
        assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
        let (a, b) = (doc.element_by_id("a").unwrap(), doc.element_by_id("b").unwrap());
        let pixel = |doc: &mut Document, x, y| {
            let frame = doc.frame(viewport());
            doc.render(&frame, 1.0).pixel(x, y)
        };
        let of = |doc: &Document, n| {
            doc.transitions()
                .iter()
                .filter(|t| t.node == n)
                .cloned()
                .collect::<Vec<_>>()
        };
        // #b fades back and forth forever, from the first update.
        let fade = of(&doc, b);
        assert_eq!(fade.len(), 1);
        assert_eq!((fade[0].property, fade[0].start), (Animatable::Opacity, 0.0));
        assert_eq!(step(&mut doc, |d| d.set_time(1.0)), Damage::None);
        let half = pixel(&mut doc, 10, 30);
        assert!(half[0].abs_diff(128) <= 1 && half[1] == 255, "{half:?}");
        assert_eq!(step(&mut doc, |d| d.set_time(3.0)), Damage::None);
        assert_eq!(pixel(&mut doc, 10, 30), half, "on its way back");
        // #a's starts when it's named, at 3s, and is drawn from the list's time.
        step(&mut doc, |d| _ = d.set_class(a, "on", true));
        let glow = of(&doc, a);
        assert_eq!(glow.len(), 1, "{glow:?}");
        assert!(glow[0].animation.is_some() && glow[0].start == 3.0);
        assert_eq!(pixel(&mut doc, 10, 10), [0, 0, 0, 255]);
        assert_eq!(step(&mut doc, |d| d.set_time(3.5)), Damage::None);
        assert_eq!(pixel(&mut doc, 10, 10), [255, 0, 0, 255]);
        // A restyle that still names it keeps its start.
        step(&mut doc, |d| _ = d.set_class(a, "tint", true));
        assert_eq!(of(&doc, a)[0].start, 3.0);
        // Over, its element's own value is drawn, and it doesn't start again on a restyle.
        assert!(matches!(step(&mut doc, |d| d.set_time(4.2)), Damage::Paint(_)));
        assert!(of(&doc, a).is_empty());
        assert_eq!(pixel(&mut doc, 10, 10), [0, 0, 255, 255]);
        step(&mut doc, |d| _ = d.set_class(a, "tint", false));
        assert!(of(&doc, a).is_empty(), "it played to its end");
        // Named again, it starts again; paused, it holds where it was.
        step(&mut doc, |d| _ = d.set_class(a, "on", false));
        step(&mut doc, |d| _ = d.set_class(a, "on", true));
        assert_eq!(of(&doc, a)[0].start, 4.2);
        step(&mut doc, |d| d.set_time(4.45));
        step(&mut doc, |d| _ = d.set_class(a, "held", true));
        let held = pixel(&mut doc, 10, 10);
        assert!(held[0].abs_diff(128) <= 1, "{held:?}");
        step(&mut doc, |d| d.set_time(6.0));
        assert_eq!(pixel(&mut doc, 10, 10), held);
        // Going on from where it was held.
        step(&mut doc, |d| _ = d.set_class(a, "held", false));
        assert!((of(&doc, a)[0].start - 5.75).abs() < 1e-6, "{:?}", of(&doc, a));
        step(&mut doc, |d| d.set_time(6.25));
        assert_eq!(pixel(&mut doc, 10, 10), [255, 0, 0, 255]);
        // Its name gone, the transition it was drawn over doesn't start (the value didn't change), and it stops.
        step(&mut doc, |d| _ = d.set_class(a, "on", false));
        assert!(of(&doc, a).is_empty());
        assert_eq!(pixel(&mut doc, 10, 10), [0, 0, 255, 255]);
        assert!(doc.is_animating(), "#b goes on");
    }

    /// A transform's transition runs in the renderer too, tied to the box's transform command and turning about
    /// its origin: moving the clock paints nothing. One with a clip path inside isn't tied, and is painted again
    /// as the clock moves. Every step draws as a fresh frame does.
    #[test]
    fn transform_transitions_run_from_the_lists_time() {
        let html = r#"<html><head><style>
            body { margin: 0; background: #fff }
            div { width: 20px; height: 20px; position: absolute; left: 0 }
            #a { top: 0; background: #ff0000; transition: transform 1s linear }
            #a.on { transform: translateX(40px) }
            #b { top: 40px; left: 40px; width: 40px; height: 10px; background: #0000ff; transform: rotate(0deg); transition: transform 1s linear }
            #b.on { transform: rotate(90deg) }
            #c { top: 80px; transition: transform 1s linear }
            #c.on { transform: translateX(40px) }
            #c i { display: block; width: 20px; height: 20px; background: #00ff00; clip-path: polygon(0 0, 100% 0, 0 100%) }
        </style></head><body><div id="a"></div><div id="b"></div><div id="c"><i></i></div></body></html>"#;
        let mut doc = Document::from_html("move.html", html);
        doc.update(viewport());
        assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
        let [a, b, c] = ["a", "b", "c"].map(|id| doc.element_by_id(id).unwrap());
        let pixel = |doc: &mut Document, x, y| {
            let frame = doc.frame(viewport());
            doc.render(&frame, 1.0).pixel(x, y)
        };
        let (white, red, blue, green) = ([255; 4], [255, 0, 0, 255], [0, 0, 255, 255], [0, 255, 0, 255]);
        let tied = |doc: &Document| {
            let list = &doc.current().unwrap().display_list;
            list.animated
                .iter()
                .filter(|&&(cmd, _)| matches!(list.cmds[cmd as usize], Cmd::PushTransform(_)))
                .count()
        };
        // From none, through a transform the box is drawn through while it moves.
        step(&mut doc, |d| _ = d.set_class(a, "on", true));
        assert_eq!(doc.transitions().len(), 1);
        assert_eq!(tied(&doc), 1);
        assert_eq!(pixel(&mut doc, 10, 10), red);
        assert_eq!(step(&mut doc, |d| d.set_time(0.5)), Damage::None);
        assert_eq!((pixel(&mut doc, 10, 10), pixel(&mut doc, 30, 10)), (white, red));
        // Turning about its center: halfway, the bar is on a diagonal (as the first ends, painted again).
        step(&mut doc, |d| _ = d.set_class(b, "on", true));
        assert_eq!(tied(&doc), 2);
        step(&mut doc, |d| d.set_time(1.0));
        assert_eq!(tied(&doc), 1);
        assert_eq!((pixel(&mut doc, 60, 45), pixel(&mut doc, 44, 45)), (blue, white));
        assert_eq!((pixel(&mut doc, 52, 37), pixel(&mut doc, 68, 53)), (blue, blue));
        step(&mut doc, |d| d.set_time(1.6));
        assert_eq!((pixel(&mut doc, 60, 60), pixel(&mut doc, 44, 45)), (blue, white));
        // Back, from where it ended, to none.
        step(&mut doc, |d| _ = d.set_class(a, "on", false));
        step(&mut doc, |d| d.set_time(2.1));
        assert_eq!(pixel(&mut doc, 30, 10), red);
        step(&mut doc, |d| d.set_time(2.7));
        assert!(doc.transitions().is_empty() && !doc.is_animating());
        assert_eq!((pixel(&mut doc, 10, 10), pixel(&mut doc, 50, 10)), (red, white));
        // A clip path inside: painted again each time, at the transition's value then.
        step(&mut doc, |d| _ = d.set_class(c, "on", true));
        assert_eq!(tied(&doc), 0);
        assert!(matches!(step(&mut doc, |d| d.set_time(3.2)), Damage::Paint(_)));
        let c_at = |doc: &mut Document| [(10, 90), (24, 84), (36, 96), (44, 84)].map(|(x, y)| pixel(doc, x, y));
        assert_eq!(c_at(&mut doc), [white, green, white, white]);
        step(&mut doc, |d| d.set_time(4.0));
        assert!(doc.transitions().is_empty());
        assert_eq!(c_at(&mut doc), [white, white, white, green]);
    }

    /// A transform's keyframes run in the renderer as a transition's do, tied to the box's transform command:
    /// moving the clock paints nothing. Percentages are of the box, worked out again when it changes size; a
    /// turn goes all the way round. Every step draws as a fresh frame does.
    #[test]
    fn transform_keyframes_run_from_the_lists_time() {
        let html = r#"<html><head><style>
            body { margin: 0; height: 100px; background: #fff }
            @keyframes slide { from { transform: translateX(0) } to { transform: translateX(100%) } }
            @keyframes spin { to { transform: rotate(360deg) } }
            div { position: absolute; left: 0 }
            #a { top: 0; width: 20px; height: 20px; background: #ff0000; animation: slide 2s linear infinite }
            #a.wide { width: 40px }
            #b { top: 40px; left: 40px; width: 40px; height: 10px; background: #0000ff; animation: spin 4s linear infinite }
        </style></head><body><div id="a"></div><div id="b"></div></body></html>"#;
        let mut doc = Document::from_html("spin.html", html);
        doc.update(viewport());
        assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
        let a = doc.element_by_id("a").unwrap();
        let pixel = |doc: &mut Document, x, y| {
            let frame = doc.frame(viewport());
            doc.render(&frame, 1.0).pixel(x, y)
        };
        let (white, red, blue) = ([255; 4], [255, 0, 0, 255], [0, 0, 255, 255]);
        let tied = |doc: &Document| {
            let list = &doc.current().unwrap().display_list;
            list.animated
                .iter()
                .filter(|&&(cmd, _)| matches!(list.cmds[cmd as usize], Cmd::PushTransform(_)))
                .count()
        };
        assert_eq!(doc.transitions().len(), 2);
        assert_eq!(tied(&doc), 2);
        assert_eq!((pixel(&mut doc, 5, 10), pixel(&mut doc, 44, 45)), (red, blue));
        // Halfway, #a is half its width along; a quarter round, #b stands on end about its center.
        assert_eq!(step(&mut doc, |d| d.set_time(1.0)), Damage::None);
        assert_eq!((pixel(&mut doc, 5, 10), pixel(&mut doc, 25, 10)), (white, red));
        assert_eq!((pixel(&mut doc, 60, 30), pixel(&mut doc, 44, 45)), (blue, white));
        // Wider, #a's 100% is its new width, from the same start.
        step(&mut doc, |d| _ = d.set_class(a, "wide", true));
        assert_eq!((pixel(&mut doc, 15, 10), pixel(&mut doc, 55, 10)), (white, red));
        // Half round, #b lies flat again: the turn goes the long way, as written.
        assert_eq!(step(&mut doc, |d| d.set_time(2.0)), Damage::None);
        assert_eq!((pixel(&mut doc, 44, 45), pixel(&mut doc, 60, 30)), (blue, white));
        assert_eq!(step(&mut doc, |d| d.set_time(3.0)), Damage::None);
        assert_eq!((pixel(&mut doc, 60, 60), pixel(&mut doc, 44, 45)), (blue, white));
    }

    /// Text only restyled is recolored from the runs and spans it drew from, kept current as it's laid out again
    /// in place, and drawn again whenever a run shows or hides, or a span gains or loses a background.
    #[test]
    fn text_recolors_from_what_it_drew() {
        let html = r#"<html><head><style>
            body { margin: 0; font-size: 14px; color: #222 }
            .dark { color: #eee }
            .dark b { color: #f80 }
            .hide b { color: transparent }
            .gone b { visibility: hidden }
            .mark i { background: yellow }
        </style></head><body><p id="t">Hello <b id="b">bold</b> and <i>it</i> too</p></body></html>"#;
        let mut doc = Document::from_html("runs.html", html);
        assert_eq!(doc.update(viewport()), Damage::Full);
        let t = doc.element_by_id("t").unwrap();
        let b = doc.element_by_id("b").unwrap();
        let bold = doc.tree().children(b).next().unwrap();
        let toggle = |doc: &mut Document, class: &str, on: bool| step(doc, |d| assert!(d.set_class(t, class, on)));
        assert!(matches!(toggle(&mut doc, "dark", true), Damage::Paint(_)));
        // Laid out again in place, the text's runs are what it draws from next.
        let d = step(&mut doc, |d| _ = d.set_text(bold, "bolt"));
        assert!(matches!(d, Damage::Paint(_)), "{d:?}");
        assert!(matches!(toggle(&mut doc, "dark", false), Damage::Paint(_)));
        // A run that hides or shows, or a span that's decorated or not, draws the text again.
        for class in ["hide", "gone", "mark"] {
            toggle(&mut doc, class, true);
            toggle(&mut doc, class, false);
        }
        assert!(matches!(toggle(&mut doc, "dark", true), Damage::Paint(_)));
        toggle(&mut doc, "mark", true);
        assert!(matches!(toggle(&mut doc, "dark", false), Damage::Paint(_)));
    }

    /// Conic gradients: stops clockwise from up around the center, or from the `from` angle; turning it draws as a
    /// fresh frame does.
    #[test]
    fn conic_gradients_draw() {
        let html = r#"<html><head><style>
            body { margin: 0; background: #fff }
            #c { width: 40px; height: 40px; background: conic-gradient(#f00 25%, #00f 0 50%, #0f0 0 75%, #000 0) }
            #c.turned { background: conic-gradient(from 90deg, #f00 90deg, #00f 0 180deg, #0f0 0 270deg, #000 0) }
        </style></head><body><div id="c"></div></body></html>"#;
        let mut doc = Document::from_html("conic.html", html);
        doc.update(viewport());
        assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
        let c = doc.element_by_id("c").unwrap();
        let quadrants = |doc: &mut Document| {
            let frame = doc.frame(viewport());
            let image = doc.render(&frame, 1.0);
            [(30, 10), (30, 30), (10, 30), (10, 10)].map(|(x, y)| image.pixel(x, y))
        };
        let (red, blue, green, black) = ([255, 0, 0, 255], [0, 0, 255, 255], [0, 255, 0, 255], [0, 0, 0, 255]);
        // Top right, bottom right, bottom left, top left.
        assert_eq!(quadrants(&mut doc), [red, blue, green, black]);
        step(&mut doc, |doc| assert!(doc.set_class(c, "turned", true)));
        assert_eq!(quadrants(&mut doc), [black, red, blue, green]);
        step(&mut doc, |doc| assert!(doc.set_class(c, "turned", false)));
        assert_eq!(quadrants(&mut doc), [red, blue, green, black]);
    }

    /// Dotted borders: round dots a border width across, one at each end of a side and a whole number of steps
    /// between, its pixels between them clear; switching to and from solid draws as a fresh frame does.
    #[test]
    fn dotted_borders_draw() {
        let html = r#"<html><head><style>
            body { margin: 0; background: #fff }
            #d { width: 40px; height: 20px; border: 4px solid #f00 }
            #d.dots { border-style: dotted }
        </style></head><body><div id="d"></div></body></html>"#;
        let mut doc = Document::from_html("dots.html", html);
        doc.update(viewport());
        assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
        let d = doc.element_by_id("d").unwrap();
        let pixel = |doc: &mut Document, x, y| {
            let frame = doc.frame(viewport());
            doc.render(&frame, 1.0).pixel(x, y)
        };
        let (red, white) = ([255, 0, 0, 255], [255, 255, 255, 255]);
        assert_eq!(pixel(&mut doc, 5, 1), red);
        step(&mut doc, |doc| assert!(doc.set_class(d, "dots", true)));
        // The top side is 48px: dots 4px across centered 2px in, six steps of 44 / 6px between.
        assert_eq!(pixel(&mut doc, 1, 1), red, "the corner's dot");
        assert_eq!(pixel(&mut doc, 5, 1), white, "between dots");
        assert_eq!(pixel(&mut doc, 9, 1), red, "the next dot");
        assert_eq!(pixel(&mut doc, 46, 1), red, "the other corner's");
        // The left side is 28px: steps of 24 / 3px.
        assert_eq!(pixel(&mut doc, 1, 10), red);
        assert_eq!(pixel(&mut doc, 1, 6), white);
        step(&mut doc, |doc| assert!(doc.set_class(d, "dots", false)));
        assert_eq!(pixel(&mut doc, 5, 1), red);
    }

    /// Background tiles: a gradient drawn in tiles of its size, placed by its position and repeated across, down,
    /// both, neither or a whole number of times; switching between them draws as a fresh frame does.
    #[test]
    fn background_tiles_draw() {
        let html = r#"<html><head><style>
            body { margin: 0; background: #fff }
            #b { width: 40px; height: 40px; background: linear-gradient(to right, #f00 50%, #00f 50%) 0 0 / 10px 10px }
            #b.x { background-repeat: repeat-x }
            #b.once { background-repeat: no-repeat; background-position: right bottom }
            #b.round { background-size: 12px 10px; background-repeat: round }
            #b.dots { background-image: radial-gradient(circle closest-side, #f00 99%, transparent) }
        </style></head><body><div id="b"></div></body></html>"#;
        let mut doc = Document::from_html("tiles.html", html);
        assert_eq!(doc.update(viewport()), Damage::Full);
        assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
        let b = doc.element_by_id("b").unwrap();
        let (red, blue, white) = ([255, 0, 0, 255], [0, 0, 255, 255], [255, 255, 255, 255]);
        let check = |doc: &mut Document, name: &str, pixels: &[((u32, u32), [u8; 4])]| {
            let frame = doc.frame(viewport());
            let image = doc.render(&frame, 1.0);
            for &((x, y), want) in pixels {
                assert_eq!(image.pixel(x, y), want, "{name} at {x}, {y}");
            }
        };
        let class = |doc: &mut Document, c: &str, on| step(doc, |d| assert!(d.set_class(b, c, on)));
        let tiled = [((2, 2), red), ((7, 2), blue), ((12, 32), red), ((17, 32), blue)];
        check(&mut doc, "repeat", &tiled);

        class(&mut doc, "x", true);
        check(
            &mut doc,
            "repeat-x",
            &[((12, 2), red), ((17, 2), blue), ((12, 15), white)],
        );
        class(&mut doc, "x", false);

        class(&mut doc, "once", true);
        let once = [
            ((32, 32), red),
            ((37, 37), blue),
            ((2, 2), white),
            ((32, 2), white),
            ((2, 32), white),
        ];
        check(&mut doc, "no-repeat", &once);
        class(&mut doc, "once", false);

        // 40px fits three and a third 12px tiles: three of 13.33px.
        class(&mut doc, "round", true);
        check(
            &mut doc,
            "round",
            &[((5, 2), red), ((8, 2), blue), ((14, 2), red), ((21, 2), blue)],
        );
        class(&mut doc, "round", false);

        // A radial gradient in each tile: a dot in its middle.
        class(&mut doc, "dots", true);
        check(
            &mut doc,
            "dots",
            &[((5, 5), red), ((0, 0), white), ((25, 35), red), ((30, 30), white)],
        );
        class(&mut doc, "dots", false);
        check(&mut doc, "repeat again", &tiled);
    }

    /// Decoration styles: a double line is two lines centered where the solid one is, dots and dashes are a
    /// repeating gradient along it, a wavy line is a stroked path; and switching between them draws as a fresh
    /// frame does.
    #[test]
    fn decoration_styles_draw() {
        let html = r#"<html><head><style>
            body { margin: 0; font-size: 20px; color: #000; background: #fff }
            p { margin: 0 0 20px }
            #t { text-decoration: underline #f00 }
            #t.double { text-decoration-style: double }
            #t.dotted { text-decoration-style: dotted }
            #t.dashed { text-decoration-style: dashed }
            #t.wavy { text-decoration-style: wavy }
        </style></head><body><p id="t">Decorated words</p></body></html>"#;
        let mut doc = Document::from_html("styles.html", html);
        assert_eq!(doc.update(viewport()), Damage::Full);
        assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
        use sprig_paint::Paint;
        use sprig_style::values::Color;
        let red = Color::from_hex(0xff0000);
        let solid = |doc: &Document| -> Vec<Rect> {
            doc.current()
                .unwrap()
                .display_list
                .cmds
                .iter()
                .filter_map(|c| match c {
                    Cmd::Fill {
                        shape,
                        paint: Paint::Solid(c),
                    } if *c == red => Some(shape.rect),
                    _ => None,
                })
                .collect()
        };
        let [line] = solid(&doc)[..] else {
            panic!("{:?}", solid(&doc))
        };
        let t = doc.element_by_id("t").unwrap();
        let class = |doc: &mut Document, c: &str, on| step(doc, |d| assert!(d.set_class(t, c, on)));

        class(&mut doc, "double", true);
        let lines = solid(&doc);
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert_eq!((lines[0].y, lines[1].y), (line.y - line.h, line.y + line.h));
        assert!(lines.iter().all(|r| r.x == line.x && r.w == line.w && r.h == line.h));
        class(&mut doc, "double", false);

        for (style, on) in [("dotted", line.h), ("dashed", 3.0 * line.h)] {
            class(&mut doc, style, true);
            assert!(solid(&doc).is_empty());
            let cmds = &doc.current().unwrap().display_list.cmds;
            let Some((rect, start, end)) = cmds.iter().find_map(|c| match c {
                Cmd::Fill {
                    shape,
                    paint:
                        Paint::Linear {
                            start,
                            end,
                            repeat: true,
                            tile: None,
                            ..
                        },
                } => Some((shape.rect, *start, *end)),
                _ => None,
            }) else {
                panic!("{style}: {cmds:?}")
            };
            assert_eq!(rect, line, "{style}");
            assert_eq!((start[0], end[0] - start[0]), (line.x.round(), 2.0 * on), "{style}");
            let frame = doc.frame(viewport());
            let image = doc.render(&frame, 1.0);
            let y = line.y as u32;
            // From the second period on, clear of the line's first, partly covered pixel.
            let x = (start[0] + 2.0 * on) as u32;
            let px = |dx: f32| image.pixel(x + dx as u32, y);
            assert_eq!(px(0.0), [255, 0, 0, 255], "{style} on");
            assert_eq!(px(on), [255, 255, 255, 255], "{style} off");
            assert_eq!(px(2.0 * on), [255, 0, 0, 255], "{style} on again");
            class(&mut doc, style, false);
        }

        class(&mut doc, "wavy", true);
        assert!(solid(&doc).is_empty());
        let cmds = &doc.current().unwrap().display_list.cmds;
        assert!(
            cmds.iter().any(|c| matches!(c, Cmd::Path { transform, .. }
                if transform[4] == line.x && transform[5] == line.y + 0.5 * line.h)),
            "{cmds:?}"
        );
        class(&mut doc, "wavy", false);
        assert_eq!(solid(&doc), [line]);
    }

    /// Decoration lines reach the text of an element and its in-flow descendants, in the color of the element
    /// that declared them, are drawn under (or, for line-through, over) the glyphs, and repaint as a fresh frame
    /// draws them when they come, go or change color, and when the text changes.
    #[test]
    fn text_decorations_draw_and_update() {
        let html = r#"<html><head><style>
            body { margin: 0; font-size: 20px; color: #000; background: #fff }
            p { width: 300px }
            .u { text-decoration: underline #f00 }
            .u.alt { text-decoration-color: #0f0 }
            .s { text-decoration-line: line-through }
            .o { text-decoration: overline }
            .dark { color: #00f }
            .abs { position: absolute; top: 100px; left: 0 }
        </style></head><body>
            <p id="t">plain <a id="a" class="u">link <b id="b">bold</b></a> <i id="s" class="s">gone</i> end</p>
            <div class="u"><span class="abs" id="free">free</span></div>
        </body></html>"#;
        let mut doc = Document::from_html("deco.html", html);
        assert_eq!(doc.update(viewport()), Damage::Full);
        assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
        assert!(doc.current().unwrap().diagnostics.is_empty());
        let id = |d: &Document, s| d.element_by_id(s).unwrap();
        let (t, a, b, s) = (id(&doc, "t"), id(&doc, "a"), id(&doc, "b"), id(&doc, "s"));
        use sprig_paint::Paint;
        use sprig_style::values::Color;
        let red = Color::from_hex(0xff0000);
        let fills = |doc: &Document, color: Color| -> Vec<Rect> {
            doc.current()
                .unwrap()
                .display_list
                .flattened()
                .cmds
                .iter()
                .filter_map(|c| match c {
                    Cmd::Fill {
                        shape,
                        paint: Paint::Solid(c),
                    } if *c == color => Some(shape.rect),
                    _ => None,
                })
                .collect()
        };
        // "link " and "bold" are two runs, each underlined in the link's red; "free" is out of flow, so isn't.
        let under = fills(&doc, red);
        assert_eq!(under.len(), 2, "{under:?}");
        let text = doc.current().unwrap().layout.box_of(t).unwrap().rect;
        for r in &under {
            assert!(r.h >= 1.0 && r.y == r.y.round(), "{r:?} is whole pixels");
            assert!(
                r.y > text.y + 0.7 * 20.0 && r.y + r.h < text.y + text.h + 1.0,
                "{r:?} under {text:?}"
            );
        }
        assert_eq!(under[0].y, under[1].y);
        assert!(
            (under[0].x + under[0].w - under[1].x).abs() < 0.5,
            "the runs' lines meet"
        );
        // The line-through, in the text's own color, crosses the middle of its letters.
        let through = fills(&doc, Color::from_hex(0x000000));
        assert_eq!(through.len(), 1, "{through:?}");
        assert!(through[0].y < under[0].y - 4.0);
        // Underlines go under the glyphs and line-throughs over them.
        let cmds = &doc.current().unwrap().display_list.flattened().cmds;
        let at = |rect: Rect| {
            cmds.iter()
                .position(|c| matches!(c, Cmd::Fill { shape, .. } if shape.rect == rect))
                .unwrap()
        };
        assert!(matches!(cmds[at(under[0]) + 1], Cmd::Glyphs { .. }));
        assert!(matches!(cmds[at(through[0]) - 1], Cmd::Glyphs { .. }));
        let frame = doc.frame(viewport());
        let image = doc.render(&frame, 1.0);
        let r = under[0];
        assert_eq!(image.pixel((r.x + 0.5 * r.w) as u32, r.y as u32), [255, 0, 0, 255]);

        // Coming, going and changing color, and over text laid out again, they repaint as a fresh frame draws.
        let class = |doc: &mut Document, n, c: &str, on| step(doc, |d| assert!(d.set_class(n, c, on)));
        assert!(matches!(class(&mut doc, a, "alt", true), Damage::Paint(_)));
        assert_eq!(fills(&doc, Color::from_hex(0x00ff00)).len(), 2);
        class(&mut doc, a, "alt", false);
        class(&mut doc, a, "u", false);
        assert!(fills(&doc, red).is_empty());
        class(&mut doc, a, "u", true);
        class(&mut doc, t, "dark", true);
        assert_eq!(
            fills(&doc, Color::from_hex(0x0000ff)).len(),
            1,
            "the line-through follows the color"
        );
        class(&mut doc, t, "dark", false);
        class(&mut doc, s, "o", true);
        class(&mut doc, s, "s", false);
        let bold = doc.tree().children(b).next().unwrap();
        let d = step(&mut doc, |d| _ = d.set_text(bold, "bolder"));
        assert!(matches!(d, Damage::Paint(_)), "{d:?}");
        step(&mut doc, |d| d.set_hovered(User::FIRST, Some(a)));
        step(&mut doc, |d| {
            _ = d.set_text(bold, "a much longer bold text that wraps onto a second line, or more")
        });
        assert!(fills(&doc, red).len() > 2, "each line it's on is underlined");
    }

    /// An outline rings the border box `outline-offset` out, its corners following the box's, after the box's
    /// children and outside its clip; an inline element's rings each line fragment, over its text. Changes to
    /// it repaint as a fresh frame draws.
    #[test]
    fn outlines_draw_and_update() {
        let html = r#"<html><head><style>
            body { margin: 0; font-size: 20px; color: #000 }
            #a { width: 100px; height: 40px; margin: 20px; border-radius: 6px; outline: 2px solid #f00;
                 outline-offset: 3px }
            #a.dash { outline-style: dashed }
            #a.blue { outline-color: #00f }
            #a.far { outline-offset: 10px }
            #a.off { outline: none }
            #k { width: 300px; height: 50px; overflow: hidden; outline: 4px auto; color: #0a0 }
            #kid { width: 500px; height: 80px; background: #888 }
            p { width: 120px }
            #s { outline: 1px dashed #00f }
            #s.thick { outline-width: 3px }
        </style></head><body>
            <div id="a"></div><div id="k"><div id="kid"></div></div>
            <p id="t">plain <span id="s">outlined words</span> end</p>
        </body></html>"#;
        let mut doc = Document::from_html("outline.html", html);
        assert_eq!(doc.update(viewport()), Damage::Full);
        assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
        use sprig_style::values::Color;
        let id = |d: &Document, s| d.element_by_id(s).unwrap();
        let (a, k, s) = (id(&doc, "a"), id(&doc, "k"), id(&doc, "s"));
        let rect = |doc: &Document, n| doc.current().unwrap().layout.box_of(n).unwrap().rect;
        // Each ring drawn in `color`: where it is in the list, and its shape, widths and dashes.
        let rings = |doc: &Document, color: u32| -> Vec<(usize, RRect, [f32; 4], [sprig_paint::Dash; 4])> {
            let color = Color::from_hex(color);
            let cmds = &doc.current().unwrap().display_list.flattened().cmds;
            cmds.iter()
                .enumerate()
                .filter_map(|(i, c)| match c {
                    Cmd::Border {
                        outer,
                        widths,
                        colors,
                        dash,
                    } if *colors == [sprig_paint::Rgba8::pack(color); 4] => Some((i, *outer, *widths, *dash)),
                    _ => None,
                })
                .collect()
        };
        let red = rings(&doc, 0xff0000);
        assert_eq!(red.len(), 1, "{red:?}");
        let r = rect(&doc, a);
        let (_, outer, widths, dashed) = red[0];
        assert_eq!(outer.rect, Rect::new(r.x - 5.0, r.y - 5.0, r.w + 10.0, r.h + 10.0));
        assert_eq!(
            (outer.radii, widths, dashed),
            ([11.0; 4], [2.0; 4], [sprig_paint::Dash::Solid; 4])
        );
        let frame = doc.frame(viewport());
        let image = doc.render(&frame, 1.0);
        let mid = (r.y + 0.5 * r.h) as u32;
        assert_eq!(image.pixel((r.x - 4.5) as u32, mid), [255, 0, 0, 255]);
        assert_ne!(
            image.pixel((r.x - 1.5) as u32, mid),
            [255, 0, 0, 255],
            "the offset is a gap"
        );

        // `auto` is solid in the current color, drawn after the overflowing child and the clip it's in.
        let green = rings(&doc, 0x00aa00);
        assert_eq!(green.len(), 1, "{green:?}");
        let (at, outer, ..) = green[0];
        let kr = rect(&doc, k);
        assert_eq!(outer.rect, Rect::new(kr.x - 4.0, kr.y - 4.0, kr.w + 8.0, kr.h + 8.0));
        let cmds = doc.current().unwrap().display_list.flattened().cmds;
        assert!(matches!(cmds[at - 1], Cmd::PopClip), "{:?}", &cmds[at - 2..=at]);
        assert!(
            matches!(cmds[at - 2], Cmd::Fill { .. }),
            "the child's background is under it"
        );

        // The inline outline is dashed around each line of the span, over all the text's glyphs.
        let blue = rings(&doc, 0x0000ff);
        assert!(blue.len() >= 2, "one ring a line: {blue:?}");
        let last_glyphs = cmds.iter().rposition(|c| matches!(c, Cmd::Glyphs { .. })).unwrap();
        for (at, outer, widths, dashed) in &blue {
            assert!(*at > last_glyphs, "over the text");
            assert_eq!((*widths, *dashed), ([1.0; 4], [sprig_paint::Dash::Dashed; 4]));
            assert!(outer.rect.h > 20.0 && outer.rect.h < 30.0, "{outer:?}");
        }

        let class = |doc: &mut Document, n, c: &str, on| step(doc, |d| assert!(d.set_class(n, c, on)));
        for c in ["dash", "blue", "far"] {
            assert!(matches!(class(&mut doc, a, c, true), Damage::Paint(_)), "{c}");
            class(&mut doc, a, c, false);
        }
        class(&mut doc, a, "off", true);
        assert!(rings(&doc, 0xff0000).is_empty());
        class(&mut doc, a, "off", false);
        class(&mut doc, s, "thick", true);
        assert!(rings(&doc, 0x0000ff).iter().all(|r| r.2 == [3.0; 4]));
        let words = doc.tree().children(s).next().unwrap();
        step(&mut doc, |d| _ = d.set_text(words, "outlined"));
        assert_eq!(rings(&doc, 0x0000ff).len(), 1);
        step(&mut doc, |d| d.set_hovered(User::FIRST, Some(s)));
        class(&mut doc, s, "thick", false);
    }

    /// Background layers draw the first on top, over the background color, and adding or dropping a layer
    /// draws as a fresh frame does.
    #[test]
    fn background_layers_stack() {
        let html = r#"<html><head><style>
            body { margin: 0; background: #fff }
            #b { width: 100px; height: 20px;
                 background: linear-gradient(90deg, #f00 25%, transparent 25%),
                             linear-gradient(90deg, transparent 50%, #00f 50%) #0f0 }
            #b.two { background-image: linear-gradient(90deg, #f00 25%, transparent 25%) }
            #b.none { background-image: none }
        </style></head><body><div id="b"></div></body></html>"#;
        let mut doc = Document::from_html("layers.html", html);
        assert_eq!(doc.update(viewport()), Damage::Full);
        assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
        let b = doc.element_by_id("b").unwrap();
        let row = |doc: &mut Document| {
            let frame = doc.frame(viewport());
            let image = doc.render(&frame, 1.0);
            [10, 40, 90].map(|x| image.pixel(x, 10))
        };
        let (red, green, blue) = ([255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]);
        // Red on top at the left, the color between, the bottom layer's blue at the right.
        assert_eq!(row(&mut doc), [red, green, blue]);
        step(&mut doc, |doc| assert!(doc.set_class(b, "two", true)));
        assert_eq!(row(&mut doc), [red, green, green]);
        step(&mut doc, |doc| assert!(doc.set_class(b, "none", true)));
        assert_eq!(row(&mut doc), [green, green, green]);
        step(&mut doc, |doc| assert!(doc.set_class(b, "two", false)));
        step(&mut doc, |doc| assert!(doc.set_class(b, "none", false)));
        assert_eq!(row(&mut doc), [red, green, blue]);
    }

    /// Repeating gradients repeat their stops, from the first to the last, across the whole box, linear and
    /// radial; one finer than half a pixel is its stops' average color; and switching between kinds draws as a
    /// fresh frame does.
    #[test]
    fn repeating_gradients_repeat() {
        let html = r#"<html><head><style>
            body { margin: 0; background: #fff }
            div { width: 100px; height: 20px }
            #l { background: repeating-linear-gradient(90deg, #f00 0 10px, #00f 10px 20px) }
            #l.plain { background: linear-gradient(90deg, #f00, #00f) }
            #r { width: 41px; height: 41px; background: repeating-radial-gradient(circle, #f00 0 5px, #00f 5px 10px) }
            #f { background: repeating-linear-gradient(90deg, #f00 0 0.1px, #00f 0.1px 0.2px) }
        </style></head><body><div id="l"></div><div id="r"></div><div id="f"></div></body></html>"#;
        let mut doc = Document::from_html("repeating.html", html);
        assert_eq!(doc.update(viewport()), Damage::Full);
        assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
        use sprig_paint::Paint;
        let fills: Vec<Paint> = doc
            .current()
            .unwrap()
            .display_list
            .cmds
            .iter()
            .filter_map(|c| match c {
                Cmd::Fill { paint, .. } => Some(paint.clone()),
                _ => None,
            })
            .collect();
        assert!(
            matches!(
                fills[..],
                [
                    Paint::Linear { repeat: true, .. },
                    Paint::Radial { repeat: true, .. },
                    Paint::Solid(_)
                ]
            ),
            "{fills:?}"
        );

        let rect = |doc: &Document, id: &str| {
            doc.current()
                .unwrap()
                .layout
                .box_of(doc.element_by_id(id).unwrap())
                .unwrap()
                .rect
        };
        let frame = doc.frame(viewport());
        let image = doc.render(&frame, 1.0);
        let (red, blue) = ([255, 0, 0, 255], [0, 0, 255, 255]);
        let l = rect(&doc, "l");
        let y = (l.y + 10.0) as u32;
        for (x, want) in [(5, red), (15, blue), (25, red), (35, blue), (85, red), (95, blue)] {
            assert_eq!(image.pixel(x, y), want, "linear at {x}");
        }
        let r = rect(&doc, "r");
        let (cx, cy) = ((r.x + 20.0) as u32, (r.y + 20.0) as u32);
        for (dx, want) in [(0, red), (7, blue), (13, red), (17, blue)] {
            assert_eq!(image.pixel(cx + dx, cy), want, "radial at {dx}");
        }
        let f = rect(&doc, "f");
        let [pr, pg, pb, pa] = image.pixel(50, (f.y + 10.0) as u32);
        assert!(
            pr.abs_diff(128) <= 1 && pg == 0 && pb.abs_diff(128) <= 1 && pa == 255,
            "{:?}",
            [pr, pg, pb, pa]
        );

        let n = doc.element_by_id("l").unwrap();
        step(&mut doc, |doc| assert!(doc.set_class(n, "plain", true)));
        step(&mut doc, |doc| assert!(doc.set_class(n, "plain", false)));
    }

    /// Double borders are two rings of a third of the width each; inset and outset shade their sides darker and
    /// lighter, grooves and ridges both ways in two halves, borders and outlines alike; and switching styles
    /// draws as a fresh frame does.
    #[test]
    fn border_styles_draw() {
        let html = r#"<html><head><style>
            body { margin: 0; background: #fff }
            div { width: 40px; height: 20px; margin: 10px }
            #d { border: 6px double #000 }
            #i { border: 4px inset #808080 }
            #g { border: 4px groove #808080 }
            #m { border: 3px solid #00f; border-top-style: double }
            #o { outline: 4px ridge #808080 }
            #d.flip, #i.flip, #g.flip { border-style: outset }
            #o.flip { outline-style: outset }
            #i.red, #g.red { border-color: #f00 }
            #o.red { outline-color: #f00 }
        </style></head><body>
            <div id="d"></div><div id="i"></div><div id="g"></div><div id="m"></div><div id="o"></div>
        </body></html>"#;
        let mut doc = Document::from_html("borders.html", html);
        assert_eq!(doc.update(viewport()), Damage::Full);
        assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
        use sprig_style::values::Color;
        // The rings drawn between `n`'s box's commands and the next box's: shape, widths and colors.
        let rings = |doc: &Document, id: &str| -> Vec<(Rect, [f32; 4], [Color; 4])> {
            let frame = doc.current().unwrap();
            let n = doc.element_by_id(id).unwrap();
            let r = frame.layout.box_of(n).unwrap().rect;
            frame
                .display_list
                .flattened()
                .cmds
                .iter()
                .filter_map(|c| match c {
                    Cmd::Border {
                        outer, widths, colors, ..
                    } if outer.rect.y < r.y + r.h && outer.rect.y + outer.rect.h > r.y => {
                        Some((outer.rect, *widths, colors.map(sprig_paint::Rgba8::color)))
                    }
                    _ => None,
                })
                .collect()
        };
        let rect = |doc: &Document, id: &str| {
            doc.current()
                .unwrap()
                .layout
                .box_of(doc.element_by_id(id).unwrap())
                .unwrap()
                .rect
        };
        let d = rings(&doc, "d");
        let r = rect(&doc, "d");
        assert_eq!(d.len(), 2, "{d:?}");
        assert_eq!((d[0].0, d[0].1), (r, [2.0; 4]));
        assert_eq!((d[1].0, d[1].1), (r.inset([4.0; 4]), [2.0; 4]));
        let frame = doc.frame(viewport());
        let image = doc.render(&frame, 1.0);
        let mid = (r.y + 0.5 * r.h) as u32;
        assert_eq!(image.pixel(r.x as u32, mid), [0, 0, 0, 255]);
        assert_eq!(image.pixel(r.x as u32 + 2, mid), [255, 255, 255, 255], "the gap");
        assert_eq!(image.pixel(r.x as u32 + 4, mid), [0, 0, 0, 255]);

        // Inset: top and left darker than the color, bottom and right lighter.
        let i = rings(&doc, "i");
        assert_eq!(i.len(), 1);
        let [top, right, bottom, left] = i[0].2;
        assert_eq!((top, right), (left, bottom));
        assert!(top.r < 0.4 && bottom.r > 0.6, "{top:?} {bottom:?}");
        // A groove: the outer half sunk, the inner raised.
        let g = rings(&doc, "g");
        assert_eq!(g.len(), 2);
        assert_eq!((g[0].2[0], g[1].2[0]), (top, bottom));
        assert_eq!((g[0].1, g[1].1), ([2.0; 4], [2.0; 4]));
        // Mixed: only the top is double.
        let m = rings(&doc, "m");
        assert_eq!(m.len(), 2);
        assert_eq!((m[0].1, m[1].1), ([1.0, 3.0, 3.0, 3.0], [1.0, 0.0, 0.0, 0.0]));
        assert_eq!(m[1].0, rect(&doc, "m").inset([2.0, 3.0, 3.0, 3.0]));
        // An outline ridge: raised outside, sunk inside.
        let o = rings(&doc, "o");
        assert_eq!(o.len(), 2);
        assert_eq!((o[0].2[0], o[1].2[0]), (bottom, top));
        // Black lightens to a gray, so its inset still shows; it doesn't darken.
        let black = Color::from_hex(0);
        let d_now = |doc: &mut Document, on| {
            step(doc, |doc| {
                assert!(doc.set_class(doc.element_by_id("d").unwrap(), "flip", on))
            })
        };
        d_now(&mut doc, true);
        let flipped = rings(&doc, "d");
        assert_eq!(flipped.len(), 1);
        assert_eq!(flipped[0].2[0].r, 84.0 / 255.0, "outset black: top and left a gray");
        assert_eq!(flipped[0].2[2], black);
        d_now(&mut doc, false);
        for id in ["i", "g", "o"] {
            let n = doc.element_by_id(id).unwrap();
            for class in ["red", "flip"] {
                step(&mut doc, |doc| assert!(doc.set_class(n, class, true)));
                step(&mut doc, |doc| assert!(doc.set_class(n, class, false)));
            }
        }
    }

    /// A line that runs past the end of a clipping container asking for an ellipsis keeps what fits with `…`
    /// after it, shadowed as its text is, with decoration lines stopping where it's cut; text that fits draws
    /// no ellipsis, and changes to the container or the text draw as a fresh frame does.
    #[test]
    fn text_overflow_ends_lines_in_an_ellipsis() {
        let html = r#"<html><head><style>
            body { margin: 0; font-size: 20px; color: #000 }
            .box { width: 100px; padding: 0 10px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis }
            #c { text-shadow: 1px 1px #f00 }
            #c.clip { text-overflow: clip }
            #c.wide { width: 1000px }
            #c.shown { overflow: visible }
            #u { text-decoration: underline }
        </style></head><body>
            <div id="c" class="box">A long line of <span id="u">surely</span> overflowing text</div>
            <div id="d" class="box">short</div>
        </body></html>"#;
        let mut doc = Document::from_html("ellipsis.html", html);
        assert_eq!(doc.update(viewport()), Damage::Full);
        assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
        use sprig_style::values::Color;
        let (black, red) = (Color::from_hex(0x000000), Color::from_hex(0xff0000));
        // Each glyph run in `color`: its glyphs' x on the page.
        let runs = |doc: &Document, color: Color| -> Vec<Vec<f32>> {
            let list = &doc.current().unwrap().display_list;
            list.cmds
                .iter()
                .filter_map(|c| match c {
                    Cmd::Glyphs {
                        color: c,
                        origin,
                        glyphs,
                        ..
                    } if *c == color => Some(list.run(*glyphs).iter().map(|g| origin[0] + g.x).collect()),
                    _ => None,
                })
                .collect()
        };
        let c = doc.element_by_id("c").unwrap();
        let edge = {
            let b = doc.current().unwrap().layout.box_of(c).unwrap().rect;
            b.x + b.w - 10.0
        };
        let text = runs(&doc, black);
        // "short" fits: its five glyphs, and no ellipsis.
        assert_eq!(text.last().unwrap().len(), 5, "{text:?}");
        let c_runs = &text[..text.len() - 1];
        let ellipsis = c_runs.last().unwrap();
        assert_eq!(ellipsis.len(), 1, "the ellipsis is one glyph: {c_runs:?}");
        let x = ellipsis[0];
        assert!(x < edge - 5.0 && x > edge - 30.0, "{x} before {edge}");
        let kept: Vec<f32> = c_runs[..c_runs.len() - 1].iter().flatten().copied().collect();
        assert!(!kept.is_empty() && kept.iter().all(|&g| g < x), "{kept:?} before {x}");
        // Its shadow too, cut the same way.
        let shadows = runs(&doc, red);
        assert_eq!(shadows.last().unwrap(), &vec![x + 1.0]);
        assert_eq!(shadows.iter().flatten().count(), kept.len() + 1);
        // The underlined span is past the cut, so its line isn't drawn.
        let lines = doc
            .current()
            .unwrap()
            .display_list
            .cmds
            .iter()
            .filter(|c| matches!(c, Cmd::Fill { .. }))
            .count();
        assert_eq!(lines, 0, "no underline past the ellipsis");

        let class = |doc: &mut Document, n, name: &str, on| step(doc, |d| assert!(d.set_class(n, name, on)));
        class(&mut doc, c, "clip", true);
        let clipped: usize = runs(&doc, black).iter().map(Vec::len).sum();
        assert!(clipped > kept.len() + 5 + 1, "clipped, it draws every glyph");
        class(&mut doc, c, "clip", false);
        for name in ["wide", "shown"] {
            class(&mut doc, c, name, true);
            assert_eq!(runs(&doc, black).iter().map(Vec::len).sum::<usize>(), clipped, "{name}");
            class(&mut doc, c, name, false);
        }
        let first = doc.tree().children(c).next().unwrap();
        step(&mut doc, |d| _ = d.set_text(first, "A "));
        let u = doc.element_by_id("u").unwrap();
        assert!(
            doc.current()
                .unwrap()
                .display_list
                .cmds
                .iter()
                .any(|c| matches!(c, Cmd::Fill { .. })),
            "the underline shows once its span is before the cut"
        );
        step(&mut doc, |d| _ = d.set_text(first, "A much longer line of "));
        step(&mut doc, |d| d.set_hovered(User::FIRST, Some(u)));
        step(&mut doc, |d| _ = d.set_text(first, "A "));
    }

    /// Text shadows draw under all of the text, each run's last shadow first, offset and blurred, in pixels as the
    /// declaring element computed them; they stay where the text is transparent, and changes repaint as a fresh
    /// frame draws. Svg text reports them.
    #[test]
    fn text_shadows_draw_and_update() {
        let html = r#"<html><head><style>
            body { margin: 0; font-size: 20px; color: #000 }
            p { width: 300px; text-shadow: 2px 3px #f00, 0 0 4px #00f }
            .em { text-shadow: 0.1em 0 #0f0 }
            .big { font-size: 40px }
            .clear { color: transparent }
            .plain { text-shadow: none }
        </style></head><body>
            <p id="t">Shadow <b id="b">bold</b> words</p>
            <div class="em"><span class="big">Big</span></div>
        </body></html>"#;
        let mut doc = Document::from_html("shadow.html", html);
        assert_eq!(doc.update(viewport()), Damage::Full);
        assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
        use sprig_style::values::Color;
        // Each glyph run: its color, blur and origin.
        let runs = |doc: &Document| -> Vec<(Color, f32, [f32; 2])> {
            let cmds = &doc.current().unwrap().display_list.cmds;
            cmds.iter()
                .filter_map(|c| match c {
                    Cmd::Glyphs {
                        color, blur, origin, ..
                    } => Some((*color, *blur, *origin)),
                    _ => None,
                })
                .collect()
        };
        let (red, blue, green) = (
            Color::from_hex(0xff0000),
            Color::from_hex(0x0000ff),
            Color::from_hex(0x00ff00),
        );
        let black = Color::from_hex(0x000000);
        let all = runs(&doc);
        // "Shadow ", "bold" and " words": the blue shadow, then the red, for each, then the text.
        let p: Vec<_> = all.iter().take(9).collect();
        for k in 0..3 {
            let (b, r, text) = (p[2 * k], p[2 * k + 1], p[6 + k]);
            assert_eq!(
                (b.0, b.1, r.0, r.1, text.0, text.1),
                (blue, 2.0, red, 0.0, black, 0.0),
                "{p:?}"
            );
            assert_eq!(b.2, text.2);
            assert_eq!(r.2, [text.2[0] + 2.0, text.2[1] + 3.0]);
        }
        // 0.1em of the div's 20px, not of the span's 40px.
        let g = all.iter().find(|r| r.0 == green).unwrap();
        let big = all.iter().rfind(|r| r.0 == black).unwrap();
        assert_eq!(g.2, [big.2[0] + 2.0, big.2[1]]);
        let frame = doc.frame(viewport());
        let image = doc.render(&frame, 1.0);
        let count = |want: fn([u8; 4]) -> bool| {
            (0..image.height)
                .flat_map(|y| (0..image.width).map(move |x| (x, y)))
                .filter(|&(x, y)| want(image.pixel(x, y)))
                .count()
        };
        assert!(
            count(|p| p[0] > 200 && p[1] < 60 && p[2] < 60) > 20,
            "the red shadow shows"
        );
        let bluish = |p: [u8; 4]| u16::from(p[2]) > u16::from(p[0].max(p[1])) + 20;
        assert!(
            count(bluish) > 100,
            "the blurred blue one too, fainter over the white canvas"
        );

        let id = |d: &Document, s| d.element_by_id(s).unwrap();
        let (t, b) = (id(&doc, "t"), id(&doc, "b"));
        let class = |doc: &mut Document, n, c: &str, on| step(doc, |d| assert!(d.set_class(n, c, on)));
        class(&mut doc, t, "clear", true);
        let now = runs(&doc);
        assert_eq!(
            now.iter().filter(|r| r.0 == red).count(),
            3,
            "shadows of transparent text stay"
        );
        assert!(
            now.iter().filter(|r| r.0 == black).count() == 1,
            "only Big's text is drawn"
        );
        class(&mut doc, t, "clear", false);
        class(&mut doc, b, "plain", true);
        assert_eq!(runs(&doc).iter().filter(|r| r.0 == red).count(), 2);
        class(&mut doc, b, "plain", false);
        let bold = doc.tree().children(b).next().unwrap();
        step(&mut doc, |d| _ = d.set_text(bold, "bolder"));
        step(&mut doc, |d| d.set_hovered(User::FIRST, Some(b)));
        step(&mut doc, |d| {
            _ = d.set_text(bold, "a much longer bold text that wraps onto a second line")
        });

        let svg = r#"<html><body><svg viewBox="0 0 10 10">
            <text x="0" y="8" style="text-shadow: 1px 1px red">x</text>
        </svg></body></html>"#;
        let mut doc = Document::from_html("svgshadow.html", svg);
        doc.update(viewport());
        let d = &doc.current().unwrap().diagnostics;
        assert!(d.iter().any(|d| d.message.contains("text shadows")), "{d:?}");
    }

    /// Floats and what clears them lay out again as a fresh frame does: a float, in a block it overhangs, made
    /// wider and floated and not, a span floated and not, a block clearing it and not, and text changed beside it.
    #[test]
    fn floats_update_as_fresh_frames() {
        let html = r#"<html><head><style>
            body { margin: 0; font-size: 14px }
            #w { width: 300px }
            .f { float: left; width: 50px; height: 40px; background: red }
            .wide { width: 120px }
            .fr { display: flow-root; background: blue }
            .cl { clear: left }
        </style></head><body><div id="w">
            <div><div id="f" class="f"></div></div>
            <p id="beside" class="fr">beside</p>
            <p id="after">some <span id="s">span</span> text</p>
        </div></body></html>"#;
        let mut doc = Document::from_html("floats.html", html);
        doc.update(viewport());
        assert!(doc.current().unwrap().diagnostics.is_empty());
        let id = |d: &Document, s| d.element_by_id(s).unwrap();
        let rect = |d: &Document, n| d.current().unwrap().layout.box_of(n).unwrap().rect;
        let (f, beside, after, span) = (id(&doc, "f"), id(&doc, "beside"), id(&doc, "after"), id(&doc, "s"));
        assert_eq!(rect(&doc, beside).x, 50.0);
        step(&mut doc, |d| assert!(d.set_class(f, "wide", true)));
        assert_eq!(rect(&doc, beside).x, 120.0);
        step(&mut doc, |d| assert!(d.set_class(after, "cl", true)));
        assert!(rect(&doc, after).y >= 40.0);
        step(&mut doc, |d| assert!(d.set_class(after, "cl", false)));
        step(&mut doc, |d| assert!(d.set_class(span, "f", true)));
        assert_eq!(rect(&doc, span).w, 50.0);
        let text = doc.tree().children(beside).next().unwrap();
        step(&mut doc, |d| _ = d.set_text(text, "beside the float, at more length"));
        step(&mut doc, |d| assert!(d.set_class(span, "f", false)));
        step(&mut doc, |d| assert!(d.set_class(f, "f", false)));
        assert_eq!(rect(&doc, beside).x, 0.0);
        step(&mut doc, |d| assert!(d.set_class(f, "f", true)));
        assert_eq!(rect(&doc, beside).x, 120.0);
    }

    /// Boxes placed against an ancestor that isn't their parent, fixed boxes and boxes lifted by `z-index` lay out
    /// and paint again as a fresh frame does: their text changed (laid out again in place), a scroll container
    /// between them scrolled, their `z-index`, position and the transform holding them switched.
    #[test]
    fn positioned_boxes_update_as_fresh_frames() {
        let html = r#"<html><head><style>
            body { margin: 0; font-size: 14px }
            #cb { position: relative; margin: 10px; height: 200px }
            #list { height: 60px; overflow: auto }
            .row { height: 30px; background: #ddd }
            #abs { position: absolute; right: 4px; top: 4px; background: red }
            #pin { position: fixed; left: 2px; bottom: 2px; background: blue }
            #up { position: relative; background: green }
            .z { z-index: 3 } .under { z-index: -2 } .turned { transform: rotate(10deg) }
            .static { position: static }
        </style></head><body><div id="cb"><div id="list">
            <div class="row"><span id="abs">placed</span></div><div class="row" id="up">up</div>
            <div class="row"><span id="pin">pinned</span></div><div class="row"></div>
        </div></div></body></html>"#;
        let mut doc = Document::from_html("positioned.html", html);
        doc.update(viewport());
        assert!(doc.current().unwrap().diagnostics.is_empty());
        let id = |d: &Document, s| d.element_by_id(s).unwrap();
        let (cb, list, abs, pin, up) = (
            id(&doc, "cb"),
            id(&doc, "list"),
            id(&doc, "abs"),
            id(&doc, "pin"),
            id(&doc, "up"),
        );
        let text = doc.tree().children(abs).next().unwrap();
        step(&mut doc, |d| _ = d.set_text(text, "placed with more words"));
        let text = doc.tree().children(pin).next().unwrap();
        step(&mut doc, |d| _ = d.set_text(text, "pinned down"));
        step(&mut doc, |d| _ = d.scroll_to(list, (0.0, 30.0)));
        step(&mut doc, |d| assert!(d.set_class(up, "z", true)));
        step(&mut doc, |d| assert!(d.set_class(up, "under", true)));
        step(&mut doc, |d| assert!(d.set_class(list, "turned", true)));
        step(&mut doc, |d| assert!(d.set_class(list, "turned", false)));
        step(&mut doc, |d| assert!(d.set_class(cb, "static", true)));
        step(&mut doc, |d| assert!(d.set_class(abs, "static", true)));
        step(&mut doc, |d| assert!(d.set_class(cb, "static", false)));
    }

    /// A float inside an inline element is laid out with its text, and says so; one in a block doesn't.
    #[test]
    fn float_in_inline_warns() {
        let html = r#"<html><head><style>
            .f { float: left; width: 20px }
        </style></head><body><p><span><b class="f">in</b></span></p><div class="f">out</div></body></html>"#;
        let mut doc = Document::from_html("floatinline.html", html);
        doc.update(viewport());
        let d = &doc.current().unwrap().diagnostics;
        assert_eq!(d.len(), 1, "{d:?}");
        assert!(d[0].message.contains("inside an inline element"), "{d:?}");
    }

    /// `letter-spacing` goes after each character, page and svg text alike. An `em` is of the font size where
    /// it's declared, and descendants inherit those pixels. Changing it, or the text, lays out as a fresh frame
    /// does.
    #[test]
    fn letter_spacing_spaces_characters() {
        let html = r#"<html><head><style>
            body { margin: 0; font-size: 16px }
            .wide { letter-spacing: 2px }
            .tight { letter-spacing: -1px }
            .em { font-size: 8px; letter-spacing: 0.25em }
            .big { font-size: 32px }
        </style></head><body>
            <p id="a">Hello</p>
            <p id="b" class="wide">Hello</p>
            <p class="em"><b class="big">Hello</b></p>
            <p class="big"><b>Hello</b></p>
            <svg viewBox="0 0 200 20" width="200" height="20">
                <text x="0" y="15">abc</text><text x="100" y="15" class="wide">abc</text>
            </svg>
        </body></html>"#;
        let mut doc = Document::from_html("spacing.html", html);
        doc.update(viewport());
        assert!(doc.current().unwrap().diagnostics.is_empty());
        // Each text's glyph positions, and its first line's width.
        let texts = |doc: &Document| -> Vec<(Vec<f32>, f32)> {
            let layout = &doc.current().unwrap().layout;
            let x = |t: &sprig_layout::TextLayout| t.paragraph.glyphs.iter().map(|g| g.x).collect();
            layout
                .texts
                .iter()
                .map(|t| (x(t), t.paragraph.lines[0].width))
                .collect()
        };
        let spaced = |plain: &(Vec<f32>, f32), spaced: &(Vec<f32>, f32), by: f32| {
            assert_eq!(plain.0.len(), spaced.0.len());
            for (i, (p, s)) in plain.0.iter().zip(&spaced.0).enumerate() {
                assert!((s - p - by * i as f32).abs() < 0.01, "glyph {i}: {p} then {s}, by {by}");
            }
            assert!((spaced.1 - plain.1 - by * plain.0.len() as f32).abs() < 0.01);
        };
        let t = texts(&doc);
        let plain = t[0].clone();
        spaced(&plain, &t[1], 2.0);
        // A quarter of 8px, inherited by the 32px text as 2px.
        spaced(&t[3], &t[2], 2.0);
        // The svg's spaced text is the plain one moved 100 and spaced 2 more per character.
        let svg_x = |doc: &Document| -> Vec<Vec<f32>> {
            let list = &doc.current().unwrap().display_list;
            let runs: Vec<Vec<f32>> = list
                .cmds
                .iter()
                .filter_map(|c| match c {
                    Cmd::Glyphs { glyphs, origin, .. } => {
                        Some(list.run(*glyphs).iter().map(|g| origin[0] + g.x).collect())
                    }
                    _ => None,
                })
                .collect();
            runs[runs.len() - 2..].to_vec()
        };
        let s = svg_x(&doc);
        let (plain_svg, wide_svg) = (&s[0], &s[1]);
        assert_eq!(plain_svg.len(), 3);
        for i in 0..3 {
            let moved = wide_svg[i] - plain_svg[i] - 100.0;
            assert!((moved - 2.0 * i as f32).abs() < 0.01, "{plain_svg:?} {wide_svg:?}");
        }
        let id = |d: &Document, s| d.element_by_id(s).unwrap();
        let (a, b) = (id(&doc, "a"), id(&doc, "b"));
        step(&mut doc, |d| assert!(d.set_class(a, "tight", true)));
        spaced(&plain, &texts(&doc)[0], -1.0);
        step(&mut doc, |d| assert!(d.set_class(b, "wide", false)));
        assert_eq!(texts(&doc)[1], plain);
        step(&mut doc, |d| assert!(d.set_class(b, "wide", true)));
        let hello = doc.tree().children(b).next().unwrap();
        step(&mut doc, |d| _ = d.set_text(hello, "Hello"));
        spaced(&plain, &texts(&doc)[1], 2.0);
        step(&mut doc, |d| _ = d.set_text(hello, "Hi"));
        assert_eq!(texts(&doc)[1].0.len(), 2);
    }

    /// `text-transform` changes the text laid out, across inline elements, and a change to it or to the text
    /// lays out as a fresh frame does. Svg text takes it too.
    #[test]
    fn text_transform_changes_case() {
        let html = r#"<html><head><style>
            body { margin: 0; font-size: 16px }
            .up { text-transform: uppercase }
            .cap { text-transform: capitalize }
            .low b { text-transform: lowercase }
        </style></head><body>
            <p id="t" class="cap">hello <b id="b">wor</b>ld and more</p>
            <p id="u">quiet</p>
            <svg viewBox="0 0 100 20" width="100" height="20">
                <text id="s" x="0" y="15" class="up">abc</text><text id="r" x="50" y="15">ABC</text>
            </svg>
        </body></html>"#;
        let mut doc = Document::from_html("case.html", html);
        doc.update(viewport());
        assert!(doc.current().unwrap().diagnostics.is_empty());
        let texts = |doc: &Document| -> Vec<String> {
            let layout = &doc.current().unwrap().layout;
            layout.texts.iter().map(|t| t.content.text.to_string()).collect()
        };
        // A word goes on through the `b`: "world" has one capital.
        assert_eq!(texts(&doc), ["Hello World And More", "quiet"]);
        let id = |d: &Document, s| d.element_by_id(s).unwrap();
        let (t, u, b) = (id(&doc, "t"), id(&doc, "u"), id(&doc, "b"));
        step(&mut doc, |d| assert!(d.set_class(t, "low", true)));
        assert_eq!(texts(&doc)[0], "Hello world And More");
        step(&mut doc, |d| assert!(d.set_class(t, "cap", false)));
        step(&mut doc, |d| assert!(d.set_class(u, "up", true)));
        assert_eq!(texts(&doc), ["hello world and more", "QUIET"]);
        // New text in a transformed element is read again, not copied as it's written.
        let quiet = doc.tree().children(u).next().unwrap();
        step(&mut doc, |d| _ = d.set_text(quiet, "loud now"));
        assert_eq!(texts(&doc)[1], "LOUD NOW");
        let wor = doc.tree().children(b).next().unwrap();
        step(&mut doc, |d| _ = d.set_text(wor, "WOR"));
        assert_eq!(texts(&doc)[0], "hello world and more");
        // The svg's two texts draw the same glyphs: "abc" in upper case is "ABC".
        let list = &doc.current().unwrap().display_list;
        let glyphs: Vec<Vec<u32>> = list
            .cmds
            .iter()
            .filter_map(|c| match c {
                Cmd::Glyphs { glyphs, .. } => Some(list.run(*glyphs).iter().map(|g| g.glyph).collect()),
                _ => None,
            })
            .collect();
        let n = glyphs.len();
        assert!(n >= 2);
        assert_eq!(glyphs[n - 2], glyphs[n - 1]);
    }

    /// Svg text doesn't draw decoration lines, so declaring one there is a warning.
    #[test]
    fn svg_text_decorations_are_reported() {
        let html = r#"<html><body><svg viewBox="0 0 10 10">
            <text x="0" y="8" style="text-decoration: underline">x</text>
        </svg></body></html>"#;
        let mut doc = Document::from_html("svgdeco.html", html);
        doc.update(viewport());
        let d = &doc.current().unwrap().diagnostics;
        assert!(d.iter().any(|d| d.code == "unsupported-value"), "{d:?}");
    }

    /// Setting a class spells the `class` attribute again, as a fresh parse of it would have it.
    #[test]
    fn set_class_spells_the_attribute() {
        let html = r#"<html><head><style>.on { color: red }</style></head><body><p id="p">a</p><p id="q" class="x">b</p></body></html>"#;
        let mut doc = Document::from_html("classes.html", html);
        doc.update(viewport());
        let class = |doc: &Document, id: &str| {
            let name = doc.atoms.get("class")?;
            let e = doc.tree().element(doc.element_by_id(id)?)?;
            Some(e.attr(name)?.value.to_string())
        };
        let (p, q) = (doc.element_by_id("p").unwrap(), doc.element_by_id("q").unwrap());
        step(&mut doc, |doc| assert!(doc.set_class(p, "on", true)));
        assert_eq!(class(&doc, "p").as_deref(), Some("on"));
        step(&mut doc, |doc| assert!(doc.set_class(q, "on", true)));
        assert_eq!(class(&doc, "q").as_deref(), Some("x on"));
        step(&mut doc, |doc| {
            assert!(doc.set_class(q, "a-class-long-enough-to-leave-the-inline-bytes", true))
        });
        assert_eq!(
            class(&doc, "q").as_deref(),
            Some("x on a-class-long-enough-to-leave-the-inline-bytes")
        );
        step(&mut doc, |doc| assert!(doc.set_class(q, "x", false)));
        assert_eq!(
            class(&doc, "q").as_deref(),
            Some("on a-class-long-enough-to-leave-the-inline-bytes")
        );
        step(&mut doc, |doc| assert!(doc.set_class(p, "on", false)));
        assert_eq!(class(&doc, "p").as_deref(), Some(""));
    }

    /// The ranges a host gives back are the ones the next patch fills.
    #[test]
    fn given_back_ranges_are_filled_again() {
        let mut doc = Document::from_html("live.html", LIVE);
        assert_eq!(doc.update(viewport()), Damage::Full);
        let a = doc.element_by_id("a").unwrap();
        let mut hovered = None;
        let mut last = None;
        for _ in 0..4 {
            let now = if hovered.is_some() { None } else { Some(a) };
            let Damage::Paint(ranges) = step(&mut doc, |d| d.set_hovered(User::FIRST, now)) else {
                panic!("a hover repaints in place");
            };
            hovered = now;
            if let Some(last) = last {
                assert_eq!(ranges.as_ptr(), last);
            }
            last = Some(ranges.as_ptr());
            doc.give_back(ranges);
        }
    }

    #[test]
    fn updates_match_a_fresh_frame() {
        let mut doc = Document::from_html("live.html", LIVE);
        assert_eq!(doc.update(viewport()), Damage::Full);
        assert_eq!(doc.update(viewport()), Damage::None);
        let a = doc.element_by_id("a").unwrap();
        let c = doc.element_by_id("c").unwrap();
        let t = doc.element_by_id("t").unwrap();

        // Hovering repaints the card's background and border, in place.
        let d = step(&mut doc, |d| d.set_hovered(User::FIRST, Some(a)));
        assert!(
            matches!(d, Damage::Paint(ref r) if r.len() == 1 && r[0].len() == 2),
            "{d:?}"
        );
        let d = step(&mut doc, |d| d.set_hovered(User::FIRST, Some(c)));
        assert!(matches!(d, Damage::Paint(ref r) if r.len() == 2), "{d:?}");
        step(&mut doc, |d| d.set_hovered(User::FIRST, None));
        // A class tested from an ancestor recolors the text inside: only its glyph runs.
        let d = step(&mut doc, |d| assert!(d.set_class(a, "dark", true)));
        assert!(matches!(d, Damage::Paint(_)), "{d:?}");
        // A box that grows repaints its background and border, in place; nothing else moved. (Before it, the
        // first card, then the title's group, opened by a transform.)
        assert_eq!(
            step(&mut doc, |d| _ = d.set_class(c, "wide", true)),
            Damage::Paint(std::iter::once(5..7).collect())
        );
        // New text the same shape as the old repaints its glyph runs, and the bold run it pushed along.
        let text = doc.tree().children(t).next().unwrap();
        let d = step(&mut doc, |d| _ = d.set_text(text, "Goodbye "));
        assert!(matches!(d, Damage::Paint(_)), "{d:?}");
        // Wrapping onto more lines moves most of this small page: it's built again.
        step(&mut doc, |d| _ = d.set_class(a, "wide", true));
        let long = "Goodbye and so long, it has been a pleasure to know you all this time ";
        assert_eq!(step(&mut doc, |d| _ = d.set_text(text, long)), Damage::Full);
        // A new layer and a new shadow change the list's shape: it's built again.
        assert_eq!(step(&mut doc, |d| _ = d.set_class(c, "faded", true)), Damage::Full);
        assert_eq!(step(&mut doc, |d| _ = d.set_class(a, "shadow", true)), Damage::Full);
        // Changes that cancel out cost nothing.
        assert_eq!(
            step(&mut doc, |d| {
                d.set_class(c, "dark", true);
                d.set_class(c, "dark", false);
            }),
            Damage::None
        );
        // Attributes: an id, and the class attribute as a whole.
        step(&mut doc, |d| _ = d.set_attr(c, "class", Some("card dark wide")));
        step(&mut doc, |d| _ = d.set_attr(a, "style", Some("background: teal")));
        // A resize lays out again.
        doc.update(Viewport {
            width: 500.0,
            ..viewport()
        });
        assert_eq!(doc.current().unwrap().viewport.width, 500.0);
    }

    /// A translate the host sets moves a box without restyling it, before its own transform, and hit testing
    /// follows it; taking it away draws the box as its style has it.
    #[test]
    fn translates_move_boxes_without_restyling() {
        let html = r#"<html><head><style>
            body { margin: 0; font-size: 14px }
            .card { width: 60px; height: 30px; background: #48c; border-radius: 4px }
            #spun { transform: rotate(90deg) }
        </style></head><body><div class="card" id="a">A</div><div class="card" id="spun">B</div>
        <p id="p">text</p></body></html>"#;
        let mut doc = Document::from_html("translate.html", html);
        doc.update(viewport());
        let (a, spun) = (doc.element_by_id("a").unwrap(), doc.element_by_id("spun").unwrap());
        assert_eq!(doc.hit_test(10.0, 10.0), Some(a));
        // A box without a transform gains one: the list is built again.
        assert_eq!(
            step(&mut doc, |d| assert!(d.set_translate(a, Some((100.0, 0.0))))),
            Damage::Full
        );
        assert_eq!(doc.translate(a), Some((100.0, 0.0)));
        assert_ne!(doc.hit_test(10.0, 10.0), Some(a));
        assert_eq!(doc.hit_test(110.0, 10.0), Some(a));
        // Moving it again rewrites its transform in place, and the same offset moves nothing.
        for x in [140.0, 20.0, 200.5] {
            let d = step(&mut doc, |d| assert!(d.set_translate(a, Some((x, 5.0)))));
            assert!(matches!(d, Damage::Paint(_)), "{x}: {d:?}");
        }
        assert!(!doc.set_translate(a, Some((200.5, 5.0))));
        assert_eq!(doc.update(viewport()), Damage::None);
        assert_eq!(doc.hit_test(210.0, 30.0), Some(a));
        // The translate comes before the box's own transform: the spun box is moved, not its turn.
        step(&mut doc, |d| _ = d.set_translate(spun, Some((0.0, 50.0))));
        let t = doc.translate(spun).unwrap();
        assert_eq!(t, (0.0, 50.0));
        assert_eq!(doc.hit_test(30.0, 95.0), Some(spun));
        // A text node can't be moved, and taking the translate away draws the box where its style has it.
        let text = doc.tree().children(doc.element_by_id("p").unwrap()).next().unwrap();
        assert!(!doc.set_translate(text, Some((1.0, 1.0))));
        step(&mut doc, |d| assert!(d.set_translate(a, None)));
        assert_eq!(doc.hit_test(10.0, 10.0), Some(a));
        assert!(!doc.set_translate(a, None));

        // Percentages are of the box's own size, as a style's would be: 50% of 60px wide, 100% of 30px tall,
        // plus pixels. A box moved by both hits where its style's translate would put it.
        let by = Translate {
            x: 10.0,
            ..Translate::percent(50.0, 100.0)
        };
        step(&mut doc, |d| assert!(d.set_offset(a, Some(by))));
        assert_eq!(doc.offset(a), Some(by));
        assert_eq!(doc.translate(a), Some((10.0, 0.0)), "the pixels alone");
        assert_ne!(doc.hit_test(5.0, 5.0), Some(a));
        assert_eq!(doc.hit_test(45.0, 35.0), Some(a));
        let d = step(&mut doc, |d| {
            assert!(d.set_offset(a, Some(Translate::percent(100.0, 0.0))))
        });
        assert!(matches!(d, Damage::Paint(_)), "{d:?}");
        assert_eq!(doc.hit_test(65.0, 5.0), Some(a));
        // It draws as the same move written in the style does.
        let live = doc.current().unwrap().display_list.clone();
        let styled = html.replace(r#"id="a">"#, r#"id="a" style="transform: translateX(100%)">"#);
        let mut fresh = Document::from_html("translate.html", &styled);
        assert_eq!(live.cmds.len(), fresh.frame(viewport()).display_list.cmds.len());
    }

    /// `dir="rtl"` lays a flex row out from the right, puts a line's start at the right, and mirrors back as
    /// `dir` goes; every step draws as a fresh frame does.
    #[test]
    fn right_to_left_mirrors_rows_and_lines() {
        let html = r#"<html><head><style>
            body { margin: 0; font-size: 10px; line-height: 10px }
            #row { display: flex; width: 200px; height: 20px; gap: 10px }
            #row > div { width: 40px; background: red }
            #t { width: 200px }
            #f { display: flex; width: 200px }
        </style></head><body><div id="row"><div id="a"></div><div id="b"></div></div><p id="t">Hi</p>
        <div id="f">Hi</div></body></html>"#;
        let mut doc = Document::from_html("rtl.html", html);
        assert_eq!(doc.update(viewport()), Damage::Full);
        let x = |doc: &Document, id: &str| {
            let node = doc.element_by_id(id).unwrap();
            doc.current()
                .unwrap()
                .layout
                .boxes
                .iter()
                .find(|b| b.node == node)
                .unwrap()
                .rect
                .x
        };
        let align = |doc: &Document| doc.current().unwrap().layout.texts[0].align;
        let f = doc.element_by_id("f").unwrap();
        // A flex row's lone text goes where its one item would: at the row's start.
        let flex_text_x = |doc: &Document| {
            let texts = &doc.current().unwrap().layout.texts;
            texts.iter().find(|t| t.owner == f).unwrap().rect.x
        };
        assert_eq!((x(&doc, "a"), x(&doc, "b")), (0.0, 50.0));
        assert_eq!(align(&doc), sprig_text::TextAlign::Start);
        assert_eq!(flex_text_x(&doc), 0.0);
        step(&mut doc, |d| assert!(d.set_attr(f, "dir", Some("rtl"))));
        assert!(flex_text_x(&doc) > 150.0, "{}", flex_text_x(&doc));
        step(&mut doc, |d| assert!(d.set_attr(f, "dir", None)));
        assert_eq!(flex_text_x(&doc), 0.0);
        let row = doc.element_by_id("row").unwrap();
        step(&mut doc, |d| assert!(d.set_attr(row, "dir", Some("rtl"))));
        assert_eq!((x(&doc, "a"), x(&doc, "b")), (160.0, 110.0));
        let t = doc.element_by_id("t").unwrap();
        step(&mut doc, |d| assert!(d.set_attr(t, "dir", Some("rtl"))));
        assert_eq!(align(&doc), sprig_text::TextAlign::End);
        step(&mut doc, |d| assert!(d.set_attr(row, "dir", None)));
        assert_eq!((x(&doc, "a"), x(&doc, "b")), (0.0, 50.0));
        step(&mut doc, |d| assert!(d.set_attr(t, "dir", Some("ltr"))));
        assert_eq!(align(&doc), sprig_text::TextAlign::Start);
    }

    /// A safe alignment puts an item that overflows its container at the start; an unsafe one, or neither, keeps
    /// the alignment and lets it overflow past the start edge.
    #[test]
    fn safe_alignment_keeps_overflow_at_the_start() {
        let html = r#"<html><head><style>
            body { margin: 0 }
            #row { display: flex; width: 100px; height: 20px; justify-content: end }
            #row.safe { justify-content: safe end }
            #row.unsafe { justify-content: unsafe end }
            #a { width: 150px; flex-shrink: 0 }
        </style></head><body><div id="row"><div id="a"></div></div></body></html>"#;
        let mut doc = Document::from_html("safe.html", html);
        assert_eq!(doc.update(viewport()), Damage::Full);
        let x = |doc: &Document| {
            let node = doc.element_by_id("a").unwrap();
            let layout = &doc.current().unwrap().layout;
            layout.boxes.iter().find(|b| b.node == node).unwrap().rect.x
        };
        assert_eq!(x(&doc), -50.0);
        let row = doc.element_by_id("row").unwrap();
        step(&mut doc, |d| assert!(d.set_attr(row, "class", Some("safe"))));
        assert_eq!(x(&doc), 0.0);
        step(&mut doc, |d| assert!(d.set_attr(row, "class", Some("unsafe"))));
        assert_eq!(x(&doc), -50.0);
        step(&mut doc, |d| assert!(d.set_attr(row, "class", Some("safe"))));
        assert_eq!(x(&doc), 0.0);
    }

    /// Items placed in named grid areas move when they change area and when the grid's template does, and draw as
    /// a fresh frame does.
    #[test]
    fn grid_areas_place_items() {
        let html = r#"<html><head><style>
            body { margin: 0 }
            #g { display: grid; width: 300px;
                 grid-template: [top] "head head" 20px [mid] "side main" 50px / [left] 100px [split] 1fr [right] }
            #g.flip { grid-template-areas: "head side" "main main" }
            #h { grid-area: head; background: red }
            #s { grid-area: side; background: green }
            #m { grid-area: main; background: blue }
            #f { grid-row: mid / -1; grid-column: split / right; background: gray }
            #m.top { grid-area: head }
        </style></head><body><div id="g"><div id="h"></div><div id="s"></div><div id="m"></div><div id="f"></div>
        </div></body></html>"#;
        let mut doc = Document::from_html("areas.html", html);
        assert_eq!(doc.update(viewport()), Damage::Full);
        let rect = |doc: &Document, id: &str| {
            let node = doc.element_by_id(id).unwrap();
            let b = doc
                .current()
                .unwrap()
                .layout
                .boxes
                .iter()
                .find(|b| b.node == node)
                .unwrap();
            (b.rect.x, b.rect.y, b.rect.w, b.rect.h)
        };
        assert_eq!(rect(&doc, "h"), (0.0, 0.0, 300.0, 20.0));
        assert_eq!(rect(&doc, "s"), (0.0, 20.0, 100.0, 50.0));
        assert_eq!(rect(&doc, "m"), (100.0, 20.0, 200.0, 50.0));
        assert_eq!(rect(&doc, "f"), (100.0, 20.0, 200.0, 50.0));
        let (g, m) = (doc.element_by_id("g").unwrap(), doc.element_by_id("m").unwrap());
        step(&mut doc, |d| assert!(d.set_class(m, "top", true)));
        assert_eq!(rect(&doc, "m"), (0.0, 0.0, 300.0, 20.0));
        step(&mut doc, |d| assert!(d.set_class(m, "top", false)));
        step(&mut doc, |d| assert!(d.set_class(g, "flip", true)));
        assert_eq!(rect(&doc, "h"), (0.0, 0.0, 100.0, 20.0));
        assert_eq!(rect(&doc, "s"), (100.0, 0.0, 200.0, 20.0));
        assert_eq!(rect(&doc, "m"), (0.0, 20.0, 300.0, 50.0));
        step(&mut doc, |d| assert!(d.set_class(g, "flip", false)));
        assert_eq!(rect(&doc, "m"), (100.0, 20.0, 200.0, 50.0));
    }

    #[test]
    fn scrolling_rewrites_one_transform() {
        let mut rows = String::new();
        for i in 0..50 {
            rows.push_str(&format!(r#"<div class="row" id="r{i}">Row {i}</div>"#));
        }
        let html = format!(
            r#"<html><head><style>
            body {{ margin: 0; font-size: 14px }}
            .list {{ height: 100px; overflow-y: scroll; padding: 4px; border: 2px solid #ccc }}
            .row {{ height: 20px; border-bottom: 1px solid #ddd; background: white }}
            .row:hover {{ background: #eef }}
            .tall {{ height: 40px }}
            .gone {{ display: none }}
        </style></head><body><div class="list" id="list">{rows}</div><p id="after">After</p></body></html>"#
        );
        let mut doc = Document::from_html("scroll.html", &html);
        assert_eq!(doc.update(viewport()), Damage::Full);
        let list = doc.element_by_id("list").unwrap();
        // 50 rows of 21 pixels between the padding, in a padding box 108 pixels tall.
        assert_eq!(doc.scroll_range(list), Some((0.0, 4.0 + 50.0 * 21.0 + 4.0 - 108.0)));
        assert_eq!(doc.scroll_range(doc.element_by_id("after").unwrap()), None);
        // Scrolling within the rows drawn rewrites the one transform they're drawn through, and the thumb.
        for dy in [10.0, 12.0, -15.0] {
            let d = step(&mut doc, |d| assert!(d.scroll_by(list, (0.0, dy))));
            assert!(
                matches!(d, Damage::Paint(ref r) if r.len() == 2 && r.iter().all(|r| r.len() == 1)),
                "{dy}: {d:?}"
            );
        }
        // Rows far from the box aren't drawn, so scrolling far draws the rows near it, as a fresh frame does.
        let drawn = |doc: &Document| {
            let cmds = &doc.current().unwrap().display_list.cmds;
            cmds.iter().filter(|c| matches!(c, Cmd::Glyphs { .. })).count()
        };
        assert!(drawn(&doc) < 40, "{} rows drawn", drawn(&doc));
        let d = step(&mut doc, |d| assert!(d.scroll_by(list, (0.0, 400.0))));
        assert!(matches!(d, Damage::Splice(_)), "{d:?}");
        assert_eq!(doc.scroll_offset(list), (0.0, 407.0));
        // It stops at either end, and sideways it doesn't scroll at all.
        assert!(doc.scroll_by(list, (0.0, 10_000.0)));
        assert!(!doc.scroll_by(list, (0.0, 10.0)));
        assert!(!doc.scroll_by(list, (25.0, 0.0)));
        step(&mut doc, |_| {});
        assert_eq!(doc.scroll_offset(list), (0.0, 950.0));
        // What's hit is the row scrolled under the point, never one scrolled out of the box.
        let box_top = 2.0 + 4.0;
        let row = |doc: &Document, i: usize| doc.element_by_id(&format!("r{i}"));
        assert_eq!(doc.hit_test(50.0, box_top + 1.0), row(&doc, 45));
        assert_eq!(doc.hit_test(50.0, 130.0), doc.element_by_id("after"));
        // The wheel scrolls the list while it can, and passes on what it can't.
        assert_eq!(doc.scroller_at(50.0, 50.0, (0.0, 10.0)), None);
        assert_eq!(doc.scroller_at(50.0, 50.0, (0.0, -10.0)), Some(list));
        assert_eq!(doc.scroller_at(50.0, 150.0, (0.0, -10.0)), None);
        // Scrolled with other changes, the rows repaint with it in place.
        let r45 = row(&doc, 45).unwrap();
        let d = step(&mut doc, |d| {
            d.set_hovered(User::FIRST, Some(r45));
            d.scroll_by(list, (0.0, -21.0));
        });
        assert!(matches!(d, Damage::Paint(_)), "{d:?}");
        // A row that grows keeps the list where it was scrolled.
        let r3 = row(&doc, 3).unwrap();
        step(&mut doc, |d| _ = d.set_class(r3, "tall", true));
        assert_eq!(doc.scroll_offset(list), (0.0, 929.0));
        assert!(doc.scroll_by(list, (0.0, 10_000.0)));
        step(&mut doc, |_| {});
        assert_eq!(doc.scroll_offset(list), (0.0, 970.0));
        // Content that shrinks scrolls back with it.
        step(&mut doc, |d| _ = d.set_class(r3, "tall", false));
        assert_eq!(doc.scroll_offset(list), (0.0, 950.0));
        step(&mut doc, |d| {
            for i in 0..45 {
                let r = row(d, i).unwrap();
                d.set_class(r, "gone", true);
            }
        });
        assert_eq!(doc.scroll_range(list), Some((0.0, 4.0 + 5.0 * 21.0 + 4.0 - 108.0)));
        assert_eq!(doc.scroll_offset(list), (0.0, 5.0));
        // The range kept from clamping is the new layout's.
        assert!(!doc.scroll_by(list, (0.0, 10_000.0)));
        assert!(doc.scroll_by(list, (0.0, -1.0)));
        step(&mut doc, |_| {});
        assert_eq!(doc.scroll_offset(list), (0.0, 4.0));
        // Content that fits leaves it unscrolled.
        step(&mut doc, |d| _ = d.set_class(row(d, 45).unwrap(), "gone", true));
        assert_eq!(doc.scroll_offset(list), (0.0, 0.0));
    }

    /// A scroll container draws only the children near its box, and every change that moves one across that
    /// edge, scrolls it, or reaches further draws as a fresh frame does; a child far away that draws into it (a
    /// shadow, a transform) is drawn.
    #[test]
    fn far_children_of_scrollers_match_fresh_frames() {
        let mut rows = String::new();
        for i in 0..80 {
            rows.push_str(&format!(r#"<div class="row" id="r{i}">Row {i}</div>"#));
        }
        let html = format!(
            r#"<html><head><style>
            body {{ margin: 0; font-size: 14px }}
            .list {{ height: 100px; overflow-y: scroll; padding: 4px }}
            .row {{ height: 20px; border-bottom: 1px solid #ddd; background: white }}
            .hot {{ background: #fee }}
            .push {{ margin-top: 300px }}
            .far {{ box-shadow: 0 -1400px 4px #000 }}
            .near {{ box-shadow: 0 -400px 4px #000 }}
            .moved {{ transform: translate(0px, -1400px) }}
        </style></head><body><div class="list" id="list">{rows}</div></body></html>"#
        );
        let mut doc = Document::from_html("far.html", &html);
        doc.update(viewport());
        let list = doc.element_by_id("list").unwrap();
        let row = |doc: &Document, i: usize| doc.element_by_id(&format!("r{i}")).unwrap();
        let class = |i: usize, c: &'static str, on: bool| move |d: &mut Document| _ = d.set_class(row(d, i), c, on);
        // A row in view repaints in place.
        assert!(matches!(step(&mut doc, class(2, "hot", true)), Damage::Paint(_)));
        // Rows pushed out of what's drawn, and back.
        step(&mut doc, class(10, "push", true));
        step(&mut doc, class(10, "push", false));
        // A far row whose shadow or transform reaches back into view is drawn.
        for c in ["far", "moved"] {
            step(&mut doc, class(70, c, true));
            let cmds = doc.current().unwrap().display_list.cmds.len();
            step(&mut doc, class(70, c, false));
            assert!(doc.current().unwrap().display_list.cmds.len() < cmds, "{c}");
        }
        // A far row whose shadow grows, still not drawn, isn't drawn again; scrolled near, the shadow it has now is.
        assert!(!matches!(step(&mut doc, class(70, "near", true)), Damage::Full));
        assert!(matches!(
            step(&mut doc, |d| _ = d.scroll_to(list, (0.0, 1000.0))),
            Damage::Full | Damage::Splice(_)
        ));
        step(&mut doc, |d| _ = d.scroll_to(list, (0.0, 0.0)));
        step(&mut doc, class(70, "near", false));
        // Scrolled a little, by a chunk, and back, every frame is a fresh one.
        for y in [10.0, 150.0, 300.0, 700.0, 1200.0, 0.0] {
            step(&mut doc, |d| _ = d.scroll_to(list, (0.0, y)));
        }
    }

    /// Counters whose glyphs change in number every frame draw as fresh frames do: each run grows and shrinks in
    /// the room it was moved to, and moves again past it, and none of that piles up glyphs until the list is built
    /// again.
    #[test]
    fn counters_change_length_in_place() {
        let mut cells = String::new();
        for i in 0..40 {
            cells.push_str(&format!(r#"<span id="n{i}">{i}</span>"#));
        }
        let html = format!(
            r#"<html><head><style>
            body {{ margin: 0; font-size: 12px }}
            .grid {{ display: grid; grid-template-columns: repeat(8, 1fr); gap: 2px }}
            span {{ text-align: right }}
        </style></head><body><div class="grid">{cells}</div></body></html>"#
        );
        let mut doc = Document::from_html("counters.html", &html);
        doc.update(viewport());
        let texts: Vec<NodeId> = (0..40)
            .map(|i| {
                let n = doc.element_by_id(&format!("n{i}")).unwrap();
                doc.tree().children(n).next().unwrap()
            })
            .collect();
        // Up to five digits and down to one, then to twelve, past any room a run was given.
        let width = |frame: usize, k: usize| match frame {
            0..40 => 1 + (frame * 7 + k * 3) % 5,
            40 => 12,
            _ => 1 + (frame + k) % 3,
        };
        for frame in 0..60 {
            let damage = step(&mut doc, |d| {
                for (k, &t) in texts.iter().enumerate() {
                    let digits: String = (0..width(frame, k))
                        .map(|j| char::from(b'0' + ((frame + j) % 10) as u8))
                        .collect();
                    d.set_text(t, &digits);
                }
            });
            assert!(matches!(damage, Damage::Paint(_)), "frame {frame}: {damage:?}");
        }
    }

    /// Scrolled into other chunks, a scroll container's children keep the units they were in, and every patch
    /// after draws as a fresh frame does: through a hidden span in a row drawn anew, rows that hold scroll
    /// containers of their own (which gain and lose their windows), and rows culled again.
    #[test]
    fn units_kept_through_chunks_match_fresh_frames() {
        let mut rows = String::new();
        for i in 0..80 {
            if i % 20 == 5 {
                rows.push_str(&format!(
                    r#"<div class="row" id="r{i}"><div class="inner" id="in{i}"><p>a</p><p>b</p><p>c</p></div></div>"#
                ));
            } else {
                rows.push_str(&format!(
                    r#"<div class="row" id="r{i}"><span id="s{i}">Row {i}</span></div>"#
                ));
            }
        }
        let html = format!(
            r#"<html><head><style>
            body {{ margin: 0; font-size: 14px }}
            .list {{ height: 100px; overflow-y: scroll; padding: 4px }}
            .row {{ height: 20px; border-bottom: 1px solid #ddd; background: white }}
            .inner {{ height: 20px; overflow-y: scroll }}
            p {{ margin: 0; height: 12px }}
            .hot {{ background: #fee }}
            .ghost {{ opacity: 0 }}
        </style></head><body><div class="list" id="list">{rows}</div></body></html>"#
        );
        let mut doc = Document::from_html("units.html", &html);
        doc.update(viewport());
        let list = doc.element_by_id("list").unwrap();
        let el = |doc: &Document, id: String| doc.element_by_id(&id).unwrap();
        let class = |id: String, c: &'static str, on: bool| move |d: &mut Document| _ = d.set_class(el(d, id), c, on);
        let to = |y: f32| move |d: &mut Document| _ = d.scroll_to(d.element_by_id("list").unwrap(), (0.0, y));
        // Hidden while culled, then drawn: the span stays in no unit, and showing it again repaints.
        step(&mut doc, class("s27".into(), "ghost", true));
        assert!(matches!(step(&mut doc, to(400.0)), Damage::Full));
        assert!(matches!(
            step(&mut doc, class("r23".into(), "hot", true)),
            Damage::Paint(_)
        ));
        step(&mut doc, class("s27".into(), "ghost", false));
        step(&mut doc, class("r27".into(), "ghost", true));
        // Back, culling them again, and on to rows with scroll containers of their own.
        step(&mut doc, to(0.0));
        step(&mut doc, class("s23".into(), "hot", true));
        for y in [840.0, 1000.0, 300.0, 1260.0, 0.0] {
            step(&mut doc, to(y));
            for i in [5, 25, 45, 65] {
                let inner = el(&doc, format!("in{i}"));
                step(&mut doc, |d| _ = d.scroll_to(inner, (0.0, 8.0)));
                step(&mut doc, class(format!("r{}", i + 1), "hot", y > 500.0));
            }
        }
        assert_eq!(doc.scroll_offset(list).1, 0.0);
    }

    /// A long list scrolls across chunks looking only at the rows near its window while they stay in order, and
    /// as a fresh frame does once a row draws far outside its place (a shadow reaching rows away), then is back.
    #[test]
    fn rows_drawn_out_of_order_scroll_as_fresh_frames_do() {
        let rows: String = (0..400)
            .map(|i| format!(r#"<div class="row" id="r{i}">Row {i}</div>"#))
            .collect();
        let html = format!(
            r#"<html><head><style>
            body {{ margin: 0; font-size: 14px }}
            .list {{ height: 120px; overflow-y: scroll }}
            .row {{ height: 20px; background: white }}
            .up {{ box-shadow: 0 -900px 0 red }}
            .down {{ box-shadow: 0 900px 0 blue }}
        </style></head><body><div class="list" id="list">{rows}</div></body></html>"#
        );
        let mut doc = Document::from_html("order.html", &html);
        doc.update(viewport());
        let class = |id: &'static str, c: &'static str, on: bool| {
            move |d: &mut Document| _ = d.set_class(d.element_by_id(id).unwrap(), c, on)
        };
        let to = |y: f32| move |d: &mut Document| _ = d.scroll_to(d.element_by_id("list").unwrap(), (0.0, y));
        for y in [700.0, 1500.0, 3100.0, 400.0] {
            step(&mut doc, to(y));
        }
        // Row 200 draws 45 rows above itself, then row 100 as far below.
        step(&mut doc, class("r200", "up", true));
        for y in [3000.0, 3400.0, 3700.0, 4100.0, 2600.0] {
            step(&mut doc, to(y));
        }
        step(&mut doc, class("r100", "down", true));
        for y in [2500.0, 2900.0, 1200.0, 300.0, 6000.0, 0.0] {
            step(&mut doc, to(y));
        }
        // Both back in place: the next full build finds the rows in order again.
        step(&mut doc, class("r200", "up", false));
        step(&mut doc, class("r100", "down", false));
        for y in [3900.0, 1900.0, 2300.0, 0.0] {
            step(&mut doc, to(y));
        }
    }

    /// Rows added to a long list and taken out of it (a feed: the newest in at the top, the oldest out at the
    /// bottom) are spliced into the list rather than built again, and draw as fresh frames do: at the top and
    /// scrolled down, rows in the middle and at the end, several at once, while a row draws far out of its place,
    /// and rows holding more than a row does.
    #[test]
    fn rows_added_and_removed_splice_as_fresh_frames_do() {
        let rows: String = (0..200)
            .map(|i| format!(r#"<div class="row"><span>Row {i}</span><span>{i}</span></div>"#))
            .collect();
        let html = format!(
            r#"<html><head><style>
            body {{ margin: 0; font-size: 14px }}
            .list {{ height: 600px; overflow-y: scroll }}
            .row {{ display: flex; justify-content: space-between; padding: 2px 8px; border-bottom: 1px solid #ccc }}
            .up {{ box-shadow: 0 -900px 0 red }}
            .card {{ background: #eef; border-radius: 4px; margin: 3px }}
            .card p {{ margin: 0; color: #336 }}
        </style></head><body><div class="list" id="list">{rows}</div></body></html>"#
        );
        let mut doc = Document::from_html("feed.html", &html);
        doc.update(viewport());
        assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
        let list = doc.element_by_id("list").unwrap();
        let builds = |doc: &Document| {
            let index = &doc.current.as_ref().unwrap().1;
            (index.builds(), index.splices())
        };
        let row = |d: &Document, k: usize| {
            let mut n = d.tree().node(list).first_child();
            for _ in 0..k {
                n = d.tree().node(n.unwrap()).next_sibling();
            }
            n.unwrap()
        };
        let feed = move |k: usize| {
            move |d: &mut Document| {
                let (first, last) = (row(d, 0), d.tree().node(list).last_child().unwrap());
                d.remove(last).unwrap();
                let new = d.insert_clone(list, Some(first), first).unwrap();
                let mut span = d.tree().node(new).first_child();
                for text in [format!("New {k}"), k.to_string()] {
                    let s = span.unwrap();
                    d.set_text(d.tree().node(s).first_child().unwrap(), &text);
                    span = d.tree().node(s).next_sibling();
                }
            }
        };
        let to = |y: f32| move |d: &mut Document| _ = d.scroll_to(list, (0.0, y));
        let before = builds(&doc);
        for k in 0..12 {
            step(&mut doc, feed(k));
        }
        assert_eq!(
            builds(&doc),
            (before.0, before.1 + 12),
            "a feed is spliced, not built again"
        );
        // Scrolled down, the rows move under the window: some into it, some out.
        step(&mut doc, to(1500.0));
        for k in 12..20 {
            step(&mut doc, feed(k));
        }
        // A row out of the middle, two in at the end, three in the middle at once, one out of view.
        step(&mut doc, |d| _ = d.remove(row(d, 80)));
        step(&mut doc, |d| {
            for _ in 0..2 {
                _ = d.insert_clone(list, None, row(d, 3));
            }
        });
        step(&mut doc, |d| {
            let at = row(d, 70);
            for k in 0..3 {
                _ = d.insert_html(
                    list,
                    Some(at),
                    &format!(r#"<div class="card"><p>Card {k}</p><p>More</p></div>"#),
                );
            }
        });
        step(&mut doc, |d| _ = d.remove(row(d, 190)));
        step(&mut doc, to(0.0));
        let before = builds(&doc);
        for k in 20..26 {
            step(&mut doc, feed(k));
        }
        assert_eq!(
            builds(&doc),
            (before.0, before.1 + 6),
            "rows of other kinds are spliced too"
        );
        // A row that draws far above itself: the rows are looked at one by one, and still spliced.
        step(&mut doc, |d| _ = d.set_class(row(d, 40), "up", true));
        for k in 26..32 {
            step(&mut doc, feed(k));
        }
        step(&mut doc, to(900.0));
        for k in 32..36 {
            step(&mut doc, feed(k));
        }
        // Every row out, then rows back in.
        step(&mut doc, |d| {
            while let Some(r) = d.tree().node(list).first_child() {
                _ = d.remove(r);
            }
        });
        step(&mut doc, |d| {
            for k in 0..3 {
                _ = d.insert_html(
                    list,
                    None,
                    &format!(r#"<div class="row"><span>a</span><span>{k}</span></div>"#),
                );
            }
        });
        for k in 36..40 {
            step(&mut doc, feed(k));
        }
    }

    /// A long list scrolled into other chunks slides its window along, the rows that left taken out of the list
    /// and those that came drawn into it, rather than building it again, and draws as fresh frames do: down a
    /// little and a lot, back, to the end, past a row that draws far outside its place, and with two lists at
    /// once. A row that holds a scroll container that clips, coming into view, builds the list again.
    #[test]
    fn windows_slide_across_chunks_as_fresh_frames_do() {
        let rows = |n: usize, p: &str| -> String {
            (0..n)
                .map(|i| format!(r#"<div class="row" id="{p}{i}"><span>Row {i}</span><b>{i}</b></div>"#))
                .collect()
        };
        let html = format!(
            r#"<html><head><style>
            body {{ margin: 0; font-size: 14px }}
            .list {{ height: 300px; overflow-y: scroll }}
            .row {{ display: flex; justify-content: space-between; height: 20px; border-bottom: 1px solid #ccc }}
            .up {{ box-shadow: 0 -900px 0 red }}
            .inner {{ height: 20px; overflow-y: scroll }}
        </style></head><body><div class="list" id="a">{}</div><div class="list" id="b">{}</div></body></html>"#,
            rows(300, "a"),
            rows(100, "b")
        );
        let mut doc = Document::from_html("slide.html", &html);
        doc.update(viewport());
        let (a, b) = (doc.element_by_id("a").unwrap(), doc.element_by_id("b").unwrap());
        let builds = |doc: &Document| {
            let index = &doc.current.as_ref().unwrap().1;
            (index.builds(), index.splices())
        };
        let to = |list: NodeId, y: f32| move |d: &mut Document| _ = d.scroll_to(list, (0.0, y));
        let before = builds(&doc);
        let mut slid = 0;
        for y in [37.0, 151.0, 160.0, 320.0, 1000.0, 990.0, 400.0, 0.0, 9000.0, 3000.0] {
            if matches!(step(&mut doc, to(a, y)), Damage::Splice(_)) {
                slid += 1;
            }
        }
        assert!(slid >= 5, "{slid}");
        assert_eq!(builds(&doc), (before.0, before.1 + slid), "slid, not built again");
        // Both lists at once.
        let before = builds(&doc);
        step(&mut doc, |d| {
            _ = d.scroll_to(a, (0.0, 1500.0));
            _ = d.scroll_to(b, (0.0, 700.0));
        });
        assert_eq!(builds(&doc), (before.0, before.1 + 1));
        // A row that draws far above itself: the rows are looked at one by one, and still slide.
        step(&mut doc, |d| {
            _ = d.set_class(d.element_by_id("a200").unwrap(), "up", true)
        });
        let before = builds(&doc);
        for y in [3000.0, 3500.0, 3900.0, 4500.0, 2500.0] {
            step(&mut doc, to(a, y));
        }
        assert_eq!(builds(&doc).0, before.0);
        // A row holding a scroll container that clips, coming into view: built again.
        step(&mut doc, |d| {
            let row = d.element_by_id("a250").unwrap();
            _ = d.insert_html(row, None, r#"<div class="inner"><p>x</p><p>y</p></div>"#);
        });
        let before = builds(&doc);
        step(&mut doc, to(a, 5100.0));
        assert_eq!(builds(&doc).0, before.0 + 1);
        step(&mut doc, to(a, 0.0));
    }

    /// Rows striped by `:nth-child` and friends restripe as rows come and go and move: every row after the
    /// change can be at a new position, and each frame draws as a fresh one does.
    #[test]
    fn nth_child_stripes_follow_inserts_removals_and_moves() {
        // With a selector that tests a row's ancestor's place (each row's subtree is styled again), and with
        // selectors that test only the rows' own (the rows are matched again, and what they hold restyled for
        // what it inherits).
        let ancestor = "li:nth-child(3n) span { color: #ff0000 }";
        let own = "li:nth-child(3n) { color: #ff0000 }";
        for extra in [ancestor, own] {
            let html = format!(
                r#"<html><head><style>
                body {{ margin: 0; font-size: 12px }}
                li {{ height: 10px; background: #ffffff }}
                li:nth-child(odd) {{ background: #dddddd }}
                {extra}
                li:nth-last-child(-n+2) {{ height: 14px }}
                li:first-of-type, li:last-of-type {{ border-left: 2px solid #0000ff }}
                p:only-of-type {{ color: #00aa00 }}
            </style></head><body><ul id="l"><li id="r1"><span>1</span></li><li id="r2"><span>2</span></li>
                <li id="r3"><span>3</span></li><li id="r4"><span>4</span></li></ul></body></html>"#
            );
            let mut doc = Document::from_html("nth.html", &html);
            doc.update(viewport());
            assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
            let index = doc.index.as_ref().unwrap();
            assert!(index.positional());
            assert_eq!(index.positional_ancestors(), extra == ancestor);
            let l = doc.element_by_id("l").unwrap();
            let id = |d: &Document, s: &str| d.element_by_id(s).unwrap();
            // At the front, in the middle, at the end.
            step(&mut doc, |d| {
                _ = d.insert_html(l, Some(id(d, "r1")), r#"<li id="r0"><span>0</span></li>"#)
            });
            step(&mut doc, |d| {
                _ = d.insert_html(l, Some(id(d, "r3")), r#"<li id="m"><span>m</span></li>"#)
            });
            step(&mut doc, |d| {
                _ = d.insert_html(l, None, r#"<li id="r5"><span>5</span></li>"#)
            });
            // Something that isn't an li, which counts for `nth-child` but not `of-type`.
            step(&mut doc, |d| _ = d.insert_html(l, Some(id(d, "r2")), "<p>note</p>"));
            step(&mut doc, |d| _ = d.move_node(id(d, "r5"), l, Some(id(d, "r0"))));
            step(&mut doc, |d| _ = d.remove(id(d, "r0")));
            step(&mut doc, |d| _ = d.remove(id(d, "m")));
            step(&mut doc, |d| _ = d.remove(id(d, "r5")));
            // Text between the rows counts for nothing.
            step(&mut doc, |d| _ = d.insert_html(l, Some(id(d, "r1")), "loose"));
            // Several in one update, and a row's own content.
            step(&mut doc, |d| {
                _ = d.remove(id(d, "r1"));
                _ = d.insert_html(l, None, r#"<li id="r6"><span>6</span></li><li><span>7</span></li>"#);
                _ = d.insert_html(id(d, "r2"), None, "<b>more</b>");
            });
        }
    }

    /// A scroll container that overflows draws its scrollbars over its content, and draws them as a fresh frame
    /// does as it scrolls, as its content grows past it in place and shrinks back, and as its style changes; its
    /// range for them is what a fresh measure finds.
    #[test]
    fn scrollbars_draw_as_fresh_frames_do() {
        let html = r#"<html><head><style>
            body { margin: 0; font-size: 13px }
            .list { width: 200px; height: 100px; overflow-y: auto }
            .row { height: 30px; white-space: nowrap }
            .tall { height: 400px }
            .thin { scrollbar-width: thin }
            .none { scrollbar-width: none }
            .colored { scrollbar-color: #ff0000 #0000ff }
        </style></head><body><div class="list" id="list">
            <div class="row" id="r0">one</div><div class="row">two</div><div class="row">three</div>
            <div class="row">four</div><div class="row">five</div>
        </div></body></html>"#;
        let mut doc = Document::from_html("bars.html", html);
        doc.update(viewport());
        assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
        let list = doc.element_by_id("list").unwrap();
        let r0 = doc.element_by_id("r0").unwrap();
        let row = doc.tree().children(r0).next().unwrap();
        // The thumbs drawn, as (x, y, w, h).
        let thumbs = |doc: &Document| -> Vec<[f32; 4]> {
            let list = &doc.current().unwrap().display_list;
            list.cmds
                .iter()
                .filter_map(|c| match c {
                    Cmd::Fill { shape, .. } if shape.radii[0] > 0.0 && shape.rect.w.min(shape.rect.h) <= 8.0 => {
                        Some([shape.rect.x, shape.rect.y, shape.rect.w, shape.rect.h])
                    }
                    _ => None,
                })
                .collect()
        };
        let fresh_range = |doc: &Document| doc.scroll_range(list).filter(|&(w, h)| w > 0.0 || h > 0.0);
        let check = |doc: &Document, what: &str| {
            assert_eq!(doc.media.scroll_range.get(&list).copied(), fresh_range(doc), "{what}");
        };
        // 150px of rows in 100: a thumb two thirds of the lane, inset 2px from its edges.
        check(&doc, "first");
        assert_eq!(thumbs(&doc), vec![[190.0, 2.0, 8.0, 96.0 * 100.0 / 150.0]]);
        step(&mut doc, |d| {
            d.scroll_to(list, (0.0, 50.0));
        });
        assert_eq!(thumbs(&doc), vec![[190.0, 2.0 + 96.0 / 3.0, 8.0, 64.0]]);
        // A row grows past the list's width in place: a horizontal bar, and the vertical one shortened for it.
        step(&mut doc, |d| {
            d.set_text(row, "a row of text long enough to reach well past the list's edge");
        });
        check(&doc, "grown");
        assert_eq!(thumbs(&doc).len(), 2);
        step(&mut doc, |d| {
            d.set_text(row, "one");
        });
        check(&doc, "shrunk");
        assert_eq!(thumbs(&doc).len(), 1);
        step(&mut doc, |d| {
            d.set_class(list, "thin", true);
        });
        assert_eq!(thumbs(&doc)[0][0], 194.0);
        step(&mut doc, |d| {
            d.set_class(list, "colored", true);
        });
        step(&mut doc, |d| {
            d.scroll_to(list, (0.0, 10.0));
        });
        step(&mut doc, |d| {
            d.set_class(list, "none", true);
        });
        assert!(thumbs(&doc).is_empty());
        step(&mut doc, |d| {
            d.set_class(list, "none", false);
            d.set_class(list, "tall", true);
        });
        check(&doc, "tall");
        assert!(thumbs(&doc).is_empty(), "nothing to scroll to");
        step(&mut doc, |d| {
            d.set_class(list, "tall", false);
        });
        check(&doc, "back");
        assert_eq!(thumbs(&doc).len(), 1);
    }

    /// How far a scrolled container scrolls, as its content is laid out again in place, is what a fresh measure
    /// finds: through text that reaches furthest and shrinks, text that passes it, text a box inside clips, an
    /// absolutely positioned row, and a row that wraps onto more lines and back; mostly taken in from what changed.
    #[test]
    fn scroll_ranges_kept_in_place_match_fresh() {
        let html = r#"<html><head><style>
            body { margin: 0; font-size: 13px }
            .list { width: 200px; height: 100px; overflow: scroll; position: relative; padding: 3px }
            .row { white-space: nowrap }
            .wrap { width: 150px }
            .clip { overflow: hidden; width: 40px; white-space: nowrap }
            .abs { position: absolute; top: 120px; left: 10px; white-space: nowrap }
        </style></head><body><div class="list" id="list">
            <div class="row" id="r0">first</div>
            <div class="row" id="r1">second</div>
            <div class="row" id="r2">third</div>
            <div class="clip" id="c">clipped</div>
            <div class="wrap" id="w">short</div>
            <div class="abs" id="a">placed</div>
            <div class="row" id="r3">last</div>
        </div></body></html>"#;
        let mut doc = Document::from_html("scroll.html", html);
        doc.update(viewport());
        let list = doc.element_by_id("list").unwrap();
        let text = |doc: &Document, id: &str| {
            let el = doc.element_by_id(id).unwrap();
            doc.tree().children(el).next().unwrap()
        };
        let long = "a row of text long enough to reach well past the list";
        let frames: [&[(&str, &str)]; 8] = [
            &[("r0", long)],
            &[("r1", "a little longer")],
            // What reached furthest shrinks: the next furthest is.
            &[("r0", "short")],
            &[("c", long), ("a", "placed further along than the rest of them all")],
            &[("w", "words enough to wrap this box onto lines below the rest")],
            &[("r2", long), ("r3", "x")],
            &[("w", "short"), ("a", "p")],
            &[("r2", "t")],
        ];
        doc.scroll_to(list, (1000.0, 1000.0));
        step(&mut doc, |_| {});
        for (f, changes) in frames.iter().enumerate() {
            step(&mut doc, |d| {
                for &(id, s) in *changes {
                    let t = text(d, id);
                    d.set_text(t, s);
                }
            });
            let fresh = doc.scroll_range(list).unwrap();
            let kept = doc.scroll_ranges.iter().find(|(n, _)| *n == list).map(|&(_, r)| r);
            assert_eq!(kept, Some(fresh), "frame {f}");
            let offset = doc.scroll_offset(list);
            assert!(
                offset.0 <= fresh.0 && offset.1 <= fresh.1,
                "frame {f}: {offset:?} in {fresh:?}"
            );
            // Scrolled as far as it goes again, for the next frame to clamp.
            doc.scroll_to(list, (1000.0, 1000.0));
            step(&mut doc, |_| {});
        }
        let updates = doc.extents.iter().find(|e| e.node == list).unwrap().updates;
        assert!(updates >= 4, "{updates} taken in place");
    }

    /// A table of numbers that all change every frame draws as a fresh frame does, through numbers that grow and
    /// shrink, cells that underline, shadow or cut their text, and a cell restyled in the same frame.
    #[test]
    fn number_tables_draw_as_fresh_frames() {
        let mut cells = String::new();
        for i in 0..24 {
            let class = ["", "u", "s", "c", "g", ""][i % 6];
            cells.push_str(&format!(r#"<span class="{class}" id="n{i}">{i}.00</span>"#));
        }
        let html = format!(
            r#"<html><head><style>
            body {{ margin: 0; font-size: 13px }}
            .grid {{ display: grid; grid-template-columns: repeat(6, 1fr); gap: 4px }}
            span {{ text-align: right }}
            .u {{ text-decoration: underline }}
            .s {{ text-shadow: 1px 1px 2px #0008 }}
            .c {{ overflow: hidden; text-overflow: ellipsis; white-space: nowrap }}
            .g {{ transform: translateX(2px) }}
            .hot {{ color: #c00 }}
        </style></head><body><div class="grid">{cells}</div></body></html>"#
        );
        let mut doc = Document::from_html("numbers.html", &html);
        assert_eq!(doc.update(viewport()), Damage::Full);
        let texts: Vec<NodeId> = (0..24)
            .map(|i| {
                let el = doc.element_by_id(&format!("n{i}")).unwrap();
                doc.tree().children(el).next().unwrap()
            })
            .collect();
        let hot = doc.element_by_id("n6").unwrap();
        let frames = [
            "{}.25", "{}.50", "{}.75", "1{}.5", "{}", "-{}.125", "{}.00", "{}.10", "9{}9.99", "{}.20",
        ];
        for (f, pattern) in frames.iter().enumerate() {
            let d = step(&mut doc, |d| {
                for (i, &t) in texts.iter().enumerate() {
                    d.set_text(t, &pattern.replace("{}", &i.to_string()));
                }
                if f % 3 == 2 {
                    d.set_class(hot, "hot", f % 2 == 0);
                }
            });
            assert!(matches!(d, Damage::Paint(_)), "{pattern}: {d:?}");
        }
    }

    /// Turning installed fonts on or off draws as a fresh frame does, whatever fonts the machine has.
    #[test]
    fn system_fonts_draw_as_fresh_frames() {
        let html = r#"<html><head><style>
            body { margin: 0; font-size: 15px }
            .serif { font-family: serif } .mono { font-family: "Courier New", monospace }
            .ui { font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif }
        </style></head><body><p class="serif">Serif text</p><p class="mono">Mono 0123</p>
        <p class="ui">Interface 中文 ☃</p></body></html>"#;
        let mut doc = Document::from_html("fonts.html", html);
        assert_eq!(doc.update(viewport()), Damage::Full);
        let off = doc.current().unwrap().display_list.clone();
        for on in [true, false, true] {
            assert_eq!(step(&mut doc, |d| d.set_system_fonts(on)), Damage::Full);
        }
        doc.set_system_fonts(false);
        doc.update(viewport());
        assert_eq!(doc.current().unwrap().display_list, off, "off again draws as before");
    }

    #[test]
    fn geometry_changes_patch_in_place() {
        let mut rows = String::new();
        for i in 0..20 {
            rows.push_str(&format!(
                r#"<div class="row"><span>row {i}</span><span class="value" id="v{i}">{i}.0</span></div>"#
            ));
        }
        let html = format!(
            r#"<html><head><style>
            body {{ margin: 0; font-size: 14px }}
            .row {{ display: flex; justify-content: space-between; padding: 2px; border-bottom: 1px solid #ddd }}
            .value {{ background: #eef; padding: 0 4px }}
            .pad {{ padding: 10px }}
        </style></head><body>{rows}</body></html>"#
        );
        let mut doc = Document::from_html("rows.html", &html);
        assert_eq!(doc.update(viewport()), Damage::Full);
        let value = |d: &Document, i: usize| d.tree().children(d.element_by_id(&format!("v{i}")).unwrap()).next();
        // A live number that gets wider moves its own box and text, and nothing else.
        for (i, t) in [(15, "1234.5"), (15, "7"), (3, "99.99"), (3, "-0.25")] {
            let n = value(&doc, i).unwrap();
            let d = step(&mut doc, |d| _ = d.set_text(n, t));
            assert!(matches!(d, Damage::Paint(_)), "{t}: {d:?}");
        }
        // A row near the bottom that grows pushes down the few after it (the page, shorter than the viewport,
        // keeps its size: a page that changes size is built again).
        let row = doc.tree().node(doc.element_by_id("v17").unwrap()).parent().unwrap();
        let d = step(&mut doc, |d| _ = d.set_class(row, "pad", true));
        assert!(matches!(d, Damage::Paint(_)), "{d:?}");
        // One near the top moves most of the page, but each row is a group: the rows after it only change the
        // transform they're drawn through, one command each (the first joins the grown row's range across the
        // end of its group).
        let row = doc.tree().node(doc.element_by_id("v1").unwrap()).parent().unwrap();
        let d = step(&mut doc, |d| _ = d.set_class(row, "pad", true));
        let Damage::Paint(ranges) = &d else { panic!("{d:?}") };
        assert_eq!(ranges.len(), 18, "{d:?}");
        assert!(ranges[1..].iter().all(|r| r.len() == 1), "{d:?}");
        let cmds = &doc.current().unwrap().display_list.cmds;
        assert!(
            ranges[1..]
                .iter()
                .all(|r| matches!(cmds[r.start], Cmd::PushTransform(_))),
            "{d:?}"
        );
    }

    /// A paragraph that draws nothing isn't drawn again when it moves or resizes; one restyled in the same update
    /// to draw something is, and one restyled to draw nothing again is left alone after.
    #[test]
    fn inert_boxes_skip_moves_but_not_restyles() {
        let html = r#"<html><head><style>
            body { margin: 0; font-size: 12px }
            .card { padding: 4px; border: 1px solid #ccc }
            .on { background: #fdd; border: 1px solid red }
            .hidden { visibility: hidden }
        </style></head><body><div class="card"><p id="p">One</p><p>Two</p></div></body></html>"#;
        let mut doc = Document::from_html("inert.html", html);
        let v = |w| Viewport {
            width: w,
            height: 300.0,
            auto_height: false,
        };
        doc.update(v(400.0));
        let p = doc.element_by_id("p").unwrap();
        let steps = [
            (380.0, None),
            (360.0, Some(("on", true))),
            (340.0, None),
            (330.0, Some(("hidden", true))),
            (320.0, None),
            (310.0, Some(("hidden", false))),
            (300.0, Some(("on", false))),
            (290.0, None),
        ];
        for (w, class) in steps {
            if let Some((class, on)) = class {
                doc.set_class(p, class, on);
            }
            let d = doc.update(v(w));
            let live = doc.current().unwrap().display_list.clone();
            let fresh = doc.frame(v(w)).display_list;
            assert_eq!(live, fresh, "{w}: {d:?}");
            if class.is_none() {
                assert!(matches!(d, Damage::Paint(_)), "{w}: {d:?}");
            }
        }
    }

    /// Cards that reflow as the window resizes are groups: each one that moves has its transform rewritten, and
    /// what's in it (its text, its button) is left as it was.
    #[test]
    fn resized_cards_move_their_groups() {
        let mut cards = String::new();
        for i in 0..12 {
            cards.push_str(&format!(
                r#"<div class="card"><p>Card {i}</p><p class="n">{i}.5 ms</p><button>Open</button></div>"#
            ));
        }
        let html = format!(
            r#"<html><head><style>
            body {{ margin: 0; font-size: 14px }}
            .grid {{ display: flex; flex-wrap: wrap; justify-content: center; gap: 8px }}
            .card {{ width: 150px; padding: 6px; background: #eee; border: 1px solid #ccc; border-radius: 4px }}
            .card p {{ margin: 0 }}
        </style></head><body><div class="grid">{cards}</div></body></html>"#
        );
        let mut doc = Document::from_html("cards.html", &html);
        assert_eq!(doc.update(viewport()), Damage::Full);
        // Centered, the cards move by whole pixels as the width changes by even ones, so only their transforms
        // change; the rows they wrap into change at 700.
        for width in [780.0, 760.0, 700.0, 800.0] {
            let v = Viewport { width, ..viewport() };
            let d = doc.update(v);
            let live = doc.current().unwrap().display_list.clone();
            assert_eq!(live, doc.frame(v).display_list, "at {width}: {d:?}");
            let Damage::Paint(ranges) = &d else {
                panic!("at {width}: {d:?}")
            };
            let changed: Vec<&Cmd> = ranges.iter().flat_map(|r| &live.cmds[r.clone()]).collect();
            assert!(!changed.is_empty(), "at {width}");
            assert!(
                changed.iter().all(|c| matches!(c, Cmd::PushTransform(_))),
                "at {width}: {changed:?}"
            );
        }
    }

    #[test]
    fn a_canvas_is_a_host_slot() {
        let html = r#"<html><head><style>
            body { margin: 0; font-size: 14px }
            .game { width: 200px; height: 100px; border: 2px solid black; padding: 3px; border-radius: 10px }
            .shift { margin-left: 30px }
        </style></head><body>
            <canvas id="plain">fallback</canvas><canvas class="game" id="game"><p>fallback</p></canvas>
            <p id="p">After</p>
        </body></html>"#;
        let mut doc = Document::from_html("canvas.html", html);
        assert_eq!(doc.update(viewport()), Damage::Full);
        assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
        let (plain, game) = (doc.element_by_id("plain").unwrap(), doc.element_by_id("game").unwrap());
        let frame = doc.current().unwrap();
        // A canvas is a block, 300 by 150 unless styled, and its children are fallback that isn't laid out.
        let rect = |n| frame.layout.box_of(n).unwrap().rect;
        assert_eq!(rect(plain), Rect::new(0.0, 0.0, 300.0, 150.0));
        assert_eq!(rect(game), Rect::new(0.0, 150.0, 210.0, 110.0));
        assert_eq!(frame.layout.texts.len(), 1, "only the paragraph after has text");
        // The host draws in the content box, with the padding edge's corners continued inward.
        let hosts: Vec<_> = frame
            .display_list
            .cmds
            .iter()
            .filter_map(|c| match c {
                Cmd::Host { node, shape } => Some((*node, *shape)),
                _ => None,
            })
            .collect();
        assert_eq!(
            hosts,
            [
                (plain, RRect::new(Rect::new(0.0, 0.0, 300.0, 150.0), [0.0; 4])),
                (game, RRect::new(Rect::new(5.0, 155.0, 200.0, 100.0), [5.0; 4])),
            ]
        );
        // A canvas that moves is patched in place.
        let d = step(&mut doc, |d| _ = d.set_class(game, "shift", true));
        assert!(matches!(d, Damage::Paint(_)), "{d:?}");
    }

    const SVG: &str = r##"<html><head><style>
        body { margin: 0; font-size: 14px; color: #0000ff }
        .icon { width: 40px; color: #00ff00 }
        .icon:hover { color: #ff0000 }
        .hot { color: #ff00ff }
    </style></head><body>
        <svg id="plain"></svg>
        <svg id="pic" width="100" height="50" viewBox="0 0 20 10">
            <rect id="r" x="0" y="0" width="10" height="10" fill="#ff0000"/>
            <g fill="none" stroke="currentColor" stroke-width="2" transform="translate(10 0)">
                <circle id="c" cx="5" cy="5" r="3"/>
            </g>
        </svg>
        <svg class="icon" id="icon" viewBox="0 0 10 10"><path id="tri" d="M0 0H10V10Z" fill="currentColor"/></svg>
        <p>After</p>
    </body></html>"##;

    #[test]
    fn svg_draws_its_shapes() {
        let mut doc = Document::from_html("svg.html", SVG);
        assert_eq!(doc.update(viewport()), Damage::Full);
        assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
        let id = |d: &Document, s| d.element_by_id(s).unwrap();
        let (plain, pic, icon) = (id(&doc, "plain"), id(&doc, "pic"), id(&doc, "icon"));
        let frame = doc.frame(viewport());
        let rect = |n| frame.layout.box_of(n).unwrap().rect;
        // Sized like an image: 300 by 150 with nothing to go on, by its attributes, or by CSS and its viewBox.
        assert_eq!(rect(plain), Rect::new(0.0, 0.0, 300.0, 150.0));
        assert_eq!(rect(pic), Rect::new(0.0, 150.0, 100.0, 50.0));
        assert_eq!(rect(icon), Rect::new(0.0, 200.0, 40.0, 40.0));
        assert_eq!(frame.layout.texts.len(), 1, "an svg's children aren't laid out");
        let paths = frame
            .display_list
            .cmds
            .iter()
            .filter(|c| matches!(c, Cmd::Path { .. }))
            .count();
        assert_eq!(paths, 3);
        let image = doc.render(&frame, 1.0);
        // The viewBox scales by 5: the red square fills the left half, the ring is drawn in the inherited
        // `currentColor` (the body's blue), and the triangle in the icon's green.
        assert_eq!(image.pixel(25, 175), [255, 0, 0, 255]);
        assert_eq!(image.pixel(75, 175), [255, 255, 255, 255], "the ring's middle is empty");
        assert_eq!(image.pixel(75, 160), [0, 0, 255, 255], "the ring");
        assert_eq!(image.pixel(35, 205), [0, 255, 0, 255]);
        assert_eq!(image.pixel(5, 235), [255, 255, 255, 255], "below the diagonal");
    }

    #[test]
    fn svg_updates_match_a_fresh_frame() {
        let mut doc = Document::from_html("svg.html", SVG);
        doc.update(viewport());
        let id = |d: &Document, s| d.element_by_id(s).unwrap();
        let (pic, icon, r, c, tri) = (
            id(&doc, "pic"),
            id(&doc, "icon"),
            id(&doc, "r"),
            id(&doc, "c"),
            id(&doc, "tri"),
        );
        // Hovering the svg recolors its `currentColor` shapes, in place.
        let d = step(&mut doc, |d| d.set_hovered(User::FIRST, Some(icon)));
        assert!(matches!(d, Damage::Paint(_)), "{d:?}");
        step(&mut doc, |d| d.set_hovered(User::FIRST, None));
        // A class on a shape, tested by a selector, repaints the svg it's in.
        let d = step(&mut doc, |d| _ = d.set_class(c, "hot", true));
        assert!(matches!(d, Damage::Paint(_)), "{d:?}");
        // Attributes change the drawing: a new color, new geometry, a shape that stops drawing.
        let d = step(&mut doc, |d| _ = d.set_attr(r, "fill", Some("#00ff00")));
        assert!(matches!(d, Damage::Paint(_)), "{d:?}");
        let d = step(&mut doc, |d| _ = d.set_attr(tri, "d", Some("M0 0H5V5Z")));
        assert!(matches!(d, Damage::Paint(_)), "{d:?}");
        step(&mut doc, |d| _ = d.set_attr(r, "fill", Some("none")));
        step(&mut doc, |d| _ = d.set_attr(r, "fill", None));
        // The svg's own size lays it out again.
        step(&mut doc, |d| _ = d.set_attr(pic, "width", Some("200")));
        step(&mut doc, |d| _ = d.set_attr(pic, "viewBox", Some("0 0 10 10")));
        assert_eq!(
            doc.current().unwrap().layout.box_of(pic).unwrap().rect,
            Rect::new(0.0, 150.0, 200.0, 50.0),
            "both sizes are given, so the viewBox's ratio doesn't apply"
        );
        step(&mut doc, |d| _ = d.set_attr(pic, "height", None));
        assert_eq!(doc.current().unwrap().layout.box_of(pic).unwrap().rect.h, 200.0);
    }

    #[test]
    fn transform_updates_match_a_fresh_frame() {
        let html = r#"<html><head><style>
            body { margin: 0 }
            .card { margin: 10px; padding: 8px; background: #eee; transform: rotate(2deg) }
            .card:hover { transform: rotate(-4deg) scale(1.1) translate(5%, 2px) }
            .flat { transform: none }
            .wide { transform-origin: left top }
            .up .inner { transform: translateY(-3px) }
        </style></head><body>
            <div class="card" id="a"><p>Card <b>text</b></p><div class="inner" id="i">inner</div></div>
        </body></html>"#;
        let mut doc = Document::from_html("t.html", html);
        doc.update(viewport());
        let a = doc.element_by_id("a").unwrap();
        // A transform that changes repaints one command: everything inside moves with it.
        let d = step(&mut doc, |d| d.set_hovered(User::FIRST, Some(a)));
        assert!(
            matches!(d, Damage::Paint(ref r) if r.len() == 1 && r[0].len() == 1),
            "{d:?}"
        );
        let d = step(&mut doc, |d| _ = d.set_class(a, "wide", true));
        assert!(matches!(d, Damage::Paint(_)), "{d:?}");
        step(&mut doc, |d| d.set_hovered(User::FIRST, None));
        // Gaining or losing a transform changes the list's shape.
        step(&mut doc, |d| _ = d.set_class(a, "up", true));
        step(&mut doc, |d| _ = d.set_class(a, "flat", true));
        step(&mut doc, |d| _ = d.set_class(a, "flat", false));
    }

    #[test]
    fn svg_gradients_paint_and_patch() {
        let html = r##"<html><head><style>
            body { margin: 0 }
            svg { width: 100px; height: 20px }
            .warm stop:first-child { stop-color: #ffff00 }
        </style></head><body>
            <svg id="s" viewBox="0 0 100 20">
                <defs>
                    <linearGradient id="g">
                        <stop offset="0" stop-color="#ff0000"/>
                        <stop offset="1" stop-color="#0000ff"/>
                    </linearGradient>
                    <linearGradient id="back" href="#g" x1="1" x2="0"/>
                    <radialGradient id="r"><stop offset="0" stop-color="#ffffff"/><stop offset="1" stop-color="#000000"/></radialGradient>
                </defs>
                <rect id="a" width="50" height="10" fill="url(#g)"/>
                <rect id="b" x="50" width="50" height="10" fill="url(#back)"/>
                <rect id="c" y="10" width="10" height="10" fill="url(#none) #00ff00"/>
                <rect id="d" x="10" y="10" width="10" height="10" fill="url(#none)"/>
                <rect id="e" x="20" y="10" width="20" height="10" fill="url(#r)"/>
            </svg>
        </body></html>"##;
        let mut doc = Document::from_html("grad.html", html);
        doc.update(viewport());
        assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
        let frame = doc.frame(viewport());
        let image = doc.render(&frame, 1.0);
        // Across each shape's own bounds; the second runs backward from the first's stops.
        let [r, _, b, _] = image.pixel(1, 5);
        assert!(r > 240 && b < 15, "{r} {b}");
        let [r, _, b, _] = image.pixel(48, 5);
        assert!(r < 15 && b > 240, "{r} {b}");
        let [r, _, b, _] = image.pixel(51, 5);
        assert!(r < 15 && b > 240, "{r} {b}");
        // A missing gradient paints the fallback, or nothing.
        assert_eq!(image.pixel(5, 15), [0, 255, 0, 255]);
        assert_eq!(image.pixel(15, 15), [255, 255, 255, 255]);
        // Radial: white at the center of its box, black past its edge.
        assert!(image.pixel(30, 15)[0] > 200);
        assert!(image.pixel(21, 11)[0] < 30, "{:?}", image.pixel(21, 11));
        // A stop's style changing repaints the shapes that use it.
        let s = doc.element_by_id("s").unwrap();
        let damage = step(&mut doc, |d| _ = d.set_class(s, "warm", true));
        assert!(matches!(damage, Damage::Paint(_)), "{damage:?}");
        let a = doc.element_by_id("a").unwrap();
        step(&mut doc, |d| _ = d.set_attr(a, "fill", Some("url(#r)")));
        step(&mut doc, |d| _ = d.set_attr(a, "stroke", Some("url(#back)")));
        step(&mut doc, |d| _ = d.set_attr(a, "fill", Some("#123456")));
        let frame = doc.current().unwrap().clone();
        let image = doc.render(&frame, 1.0);
        assert_eq!(image.pixel(25, 5), [0x12, 0x34, 0x56, 255]);
    }

    /// A 100 by 100, one-second animation at 10 fps: a 20 by 20 red square sliding from x 10 to x 90.
    const SLIDE: &str = r##"{"v":"5.7.0","fr":10,"ip":0,"op":10,"w":100,"h":100,"layers":[
        {"ty":4,"ind":1,"ip":0,"op":10,"st":0,"ks":{},"shapes":[
            {"ty":"rc","p":{"a":1,"k":[{"t":0,"s":[10,50],"o":{"x":0,"y":0},"i":{"x":1,"y":1}},{"t":10,"s":[90,50]}]},
             "s":{"a":0,"k":[20,20]},"r":{"a":0,"k":0}},
            {"ty":"fl","c":{"a":0,"k":[1,0,0,1]},"o":{"a":0,"k":100},"r":1}]}]}"##;

    /// A 4 by 2 image: red on the left half, blue on the right.
    fn halves() -> Arc<sprig_image::Image> {
        let mut px = Vec::new();
        for _ in 0..2 {
            for x in 0..4 {
                px.extend_from_slice(if x < 2 { &[255, 0, 0, 255] } else { &[0, 0, 255, 255] });
            }
        }
        Arc::new(sprig_image::Image::from_rgba8(4, 2, px).unwrap())
    }

    #[test]
    fn imgs_show_their_images_sized_and_fitted() {
        let html = r#"<html><head><style>
            body { margin: 0 }
            #a { width: 40px }
            #b { width: 40px; height: 40px; object-fit: contain }
            #d { width: 40px; image-rendering: pixelated }
        </style></head><body>
            <img id="a" src="halves.png">
            <img id="b" src="halves.png">
            <img id="c" src="missing.png" width="10" height="10">
            <img id="d" src="halves.png">
            <img id="e" src="halves.png">
        </body></html>"#;
        let mut doc = Document::from_html("img.html", html);
        assert_eq!(doc.update(viewport()), Damage::Full);
        let height = |doc: &Document, id: &str| {
            let n = doc.element_by_id(id).unwrap();
            doc.current().unwrap().layout.box_of(n).unwrap().rect.h
        };
        // Nothing to show yet: empty, but for the one whose attributes size it.
        assert_eq!(height(&doc, "a"), 0.0);
        assert_eq!(height(&doc, "c"), 10.0);
        step(&mut doc, |d| d.set_image("halves.png", halves()));
        // Its width given, its height keeps the image's shape; with neither, it's the image's size.
        assert_eq!(height(&doc, "a"), 20.0);
        assert_eq!(height(&doc, "b"), 40.0);
        assert_eq!(height(&doc, "e"), 2.0);
        let image = doc.render(&doc.current().unwrap().clone(), 1.0);
        assert_eq!(image.pixel(5, 10), [255, 0, 0, 255]);
        assert_eq!(image.pixel(35, 10), [0, 0, 255, 255]);
        // Contained, centered in its 40 by 40 box (from y 20): white above and below the image.
        assert_eq!(image.pixel(5, 25), [255, 255, 255, 255]);
        assert_eq!(image.pixel(5, 40), [255, 0, 0, 255]);
        assert_eq!(image.pixel(5, 55), [255, 255, 255, 255]);
        // Smooth blends the halves where they meet; pixelated doesn't (it starts at y 70).
        let blended = image.pixel(19, 10);
        assert!(blended[0] < 255 && blended[2] > 0, "{blended:?}");
        assert_eq!(image.pixel(19, 80), [255, 0, 0, 255]);
        assert_eq!(image.pixel(20, 80), [0, 0, 255, 255]);

        // Another src shows what's loaded under it: nothing, until it's back.
        let a = doc.element_by_id("a").unwrap();
        step(&mut doc, |d| _ = d.set_attr(a, "src", Some("missing.png")));
        assert_eq!(height(&doc, "a"), 0.0);
        step(&mut doc, |d| _ = d.set_attr(a, "src", Some("halves.png")));
        assert_eq!(height(&doc, "a"), 20.0);
        // A load that fails says why.
        assert!(doc.load_image("bad.png", b"not an image").is_err());
        step(&mut doc, |d| d.remove_image("halves.png"));
        assert_eq!(height(&doc, "e"), 0.0);
    }

    #[test]
    fn backgrounds_show_images_sized_placed_and_repeated() {
        let html = r#"<html><head><style>
            body { margin: 0 }
            div { width: 40px; image-rendering: pixelated }
            #t { height: 20px; background: url(halves.png) }
            #c { height: 40px; background: url("halves.png") center / contain no-repeat }
            #s { height: 10px; background: url(halves.png) 0 0 / 20px auto repeat-x }
            #s.other { background-image: url(other.png) }
            #s:hover { background-image: url(hover.png) }
        </style></head><body>
            <div id="t"></div><div id="c"></div><div id="s"></div>
            <div id="i" style="height: 10px; background: url(inline.png), linear-gradient(#0f0, #0f0)"></div>
        </body></html>"#;
        let mut doc = Document::from_html("bg.html", html);
        // What the sheets and inline styles name, whether a rule matches yet or not.
        let mut asked = Vec::new();
        doc.load_images_with(|src| {
            asked.push(src.to_string());
            Err("not here".into())
        });
        asked.sort();
        assert_eq!(asked, ["halves.png", "hover.png", "inline.png", "other.png"]);
        assert_eq!(
            doc.diagnostics().iter().filter(|d| d.code == "missing-image").count(),
            4
        );
        doc.update(viewport());
        let pixels = |doc: &mut Document, at: &[(u32, u32)]| {
            let image = doc.render(&doc.current().unwrap().clone(), 1.0);
            at.iter().map(|&(x, y)| image.pixel(x, y)).collect::<Vec<_>>()
        };
        const R: [u8; 4] = [255, 0, 0, 255];
        const B: [u8; 4] = [0, 0, 255, 255];
        const W: [u8; 4] = [255, 255, 255, 255];
        const G: [u8; 4] = [0, 255, 0, 255];
        // Nothing loaded: the image layers draw nothing, the gradient under one still does.
        assert_eq!(pixels(&mut doc, &[(1, 10), (5, 40), (5, 65), (5, 75)]), [W, W, W, G]);
        step(&mut doc, |d| d.set_image("halves.png", halves()));
        // Its natural size, repeated; contained and centered, once; 20 px wide keeping its shape, across only.
        let at = [
            (0, 1),
            (2, 1),
            (4, 19),
            (6, 19),
            (5, 25),
            (5, 35),
            (35, 35),
            (5, 55),
            (5, 65),
            (15, 65),
            (25, 65),
            (35, 65),
        ];
        assert_eq!(pixels(&mut doc, &at), [R, B, R, B, W, R, B, W, R, B, R, B]);
        let s = doc.element_by_id("s").unwrap();
        step(&mut doc, |d| _ = d.set_class(s, "other", true));
        assert_eq!(pixels(&mut doc, &[(5, 65)]), [W]);
        step(&mut doc, |d| d.set_image("other.png", halves()));
        assert_eq!(pixels(&mut doc, &[(5, 65), (15, 65)]), [R, B]);
        step(&mut doc, |d| d.set_image("inline.png", halves()));
        assert_eq!(pixels(&mut doc, &[(0, 75), (2, 75)]), [R, B]);
        step(&mut doc, |d| d.remove_image("halves.png"));
        assert_eq!(pixels(&mut doc, &[(0, 1), (5, 35), (5, 65)]), [W, W, R]);
    }

    #[test]
    fn lottie_plays_by_the_clock() {
        let html = r#"<html><head><style>
            body { margin: 0 }
            #wide { width: 100px; height: 50px }
        </style></head><body>
            <lottie id="l" src="slide.json" width="200" height="200">fallback text</lottie>
            <lottie id="wide" src="slide.json" loop></lottie>
        </body></html>"#;
        let mut doc = Document::from_html("lottie.html", html);
        assert_eq!(doc.update(viewport()), Damage::Full);
        assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
        assert!(!doc.is_animating());
        let warnings = doc.set_animation("slide.json", SLIDE).unwrap();
        assert!(warnings.is_empty(), "{warnings:?}");
        assert!(doc.set_animation("bad.json", "{}").is_err());
        step(&mut doc, |_| {});
        assert!(doc.is_animating());
        let frame = doc.current().unwrap().clone();
        // Its children are fallback content, not laid out.
        assert!(frame.layout.texts.is_empty());
        let image = doc.render(&frame, 1.0);
        // Twice its size in the 200 by 200 box: the square spans 0 to 40 across, 80 to 120 down.
        assert_eq!(image.pixel(20, 100), [255, 0, 0, 255]);
        assert_eq!(image.pixel(60, 100), [255, 255, 255, 255]);
        // Half its size, centered in the 100 by 50 box below: x 25 to 75, the square at 25 to 35.
        assert_eq!(image.pixel(30, 225), [255, 0, 0, 255]);
        assert_eq!(image.pixel(20, 225), [255, 255, 255, 255]);

        // Half way, the square has moved; only its command changes.
        let d = step(&mut doc, |d| d.set_time(0.5));
        assert!(matches!(d, Damage::Paint(ref r) if r.len() == 2), "{d:?}");
        let image = doc.render(&doc.current().unwrap().clone(), 1.0);
        assert_eq!(image.pixel(100, 100), [255, 0, 0, 255]);
        assert_eq!(image.pixel(20, 100), [255, 255, 255, 255]);
        // The same time again repaints nothing.
        assert_eq!(step(&mut doc, |d| d.set_time(0.5)), Damage::None);

        // Past the end, the first holds its last frame and the looping one goes round again.
        step(&mut doc, |d| d.set_time(1.25));
        assert!(doc.is_animating());
        let image = doc.render(&doc.current().unwrap().clone(), 1.0);
        assert_eq!(image.pixel(179, 100), [255, 0, 0, 255]);
        assert_eq!(image.pixel(36, 225), [255, 0, 0, 255]);
        let wide = doc.element_by_id("wide").unwrap();
        step(&mut doc, |d| _ = d.set_attr(wide, "loop", None));
        assert!(!doc.is_animating());
        assert_eq!(step(&mut doc, |d| d.set_time(3.0)), Damage::None);

        // Another src plays what's loaded under it: nothing, until it's back.
        let l = doc.element_by_id("l").unwrap();
        step(&mut doc, |d| _ = d.set_attr(l, "src", Some("missing.json")));
        let image = doc.render(&doc.current().unwrap().clone(), 1.0);
        assert_eq!(image.pixel(179, 100), [255, 255, 255, 255]);
        step(&mut doc, |d| _ = d.set_attr(l, "src", Some("slide.json")));
        let image = doc.render(&doc.current().unwrap().clone(), 1.0);
        assert_eq!(image.pixel(179, 100), [255, 0, 0, 255]);

        // A new size refits it; a new animation replaces it.
        step(&mut doc, |d| _ = d.set_attr(l, "width", Some("100")));
        step(&mut doc, |d| {
            d.set_animation("slide.json", &SLIDE.replace("[1,0,0,1]", "[0,0,1,1]"))
                .unwrap();
        });
        let image = doc.render(&doc.current().unwrap().clone(), 1.0);
        assert_eq!(image.pixel(89, 100), [0, 0, 255, 255]);
    }

    /// Many copies of an animation, at a few sizes, draw each frame as a fresh frame does, as they play, move,
    /// resize and hide.
    #[test]
    fn many_animations_draw_as_fresh_frames() {
        let mut copies = String::new();
        for i in 0..12 {
            let size = [40, 40, 60, 40][i % 4];
            copies.push_str(&format!(
                r#"<lottie id="l{i}" src="slide.json" width="{size}" height="{size}" loop></lottie>"#
            ));
        }
        let html = format!(
            r#"<html><head><style>
            body {{ margin: 0 }}
            #row {{ display: flex; flex-wrap: wrap; gap: 3px }}
            #row.wide {{ padding-left: 7px }}
            .hidden {{ visibility: hidden }}
        </style></head><body><div id="row">{copies}</div></body></html>"#
        );
        let mut doc = Document::from_html("spinners.html", &html);
        doc.update(viewport());
        doc.set_animation("slide.json", SLIDE).unwrap();
        step(&mut doc, |_| {});
        let row = doc.element_by_id("row").unwrap();
        let (l3, l5) = (doc.element_by_id("l3").unwrap(), doc.element_by_id("l5").unwrap());
        for f in 1..16 {
            let d = step(&mut doc, |d| {
                d.set_time(f as f64 * 0.07);
                match f {
                    4 | 9 => _ = d.set_class(row, "wide", f == 4),
                    6 => _ = d.set_attr(l3, "width", Some("50")),
                    11 | 13 => _ = d.set_class(l5, "hidden", f == 11),
                    _ => {}
                }
            });
            assert!(matches!(d, Damage::Paint(_) | Damage::Full), "{f}: {d:?}");
            if [1, 2, 3, 8].contains(&f) {
                assert!(matches!(d, Damage::Paint(_)), "{f}: {d:?}");
            }
        }
    }

    #[test]
    fn svg_paint_is_css() {
        let html = r##"<html><head><style>
            body { margin: 0; color: #0000ff }
            svg { width: 30px; height: 30px; fill: #00ff00 }
            .css rect { fill: #ff0000 }
            .outline { fill: none; stroke: currentColor; stroke-width: 4 }
            .outline:hover { stroke: #ff00ff }
        </style></head><body>
            <svg id="a" viewBox="0 0 30 30"><rect width="30" height="30"/></svg>
            <svg id="b" viewBox="0 0 30 30"><rect width="30" height="30" fill="#000000"/></svg>
            <svg id="c" class="css" viewBox="0 0 30 30"><rect width="30" height="30" fill="#000000"/></svg>
            <svg id="d" class="outline" viewBox="0 0 30 30"><rect x="5" y="5" width="20" height="20"/></svg>
        </body></html>"##;
        let mut doc = Document::from_html("svgcss.html", html);
        doc.update(viewport());
        assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
        let frame = doc.frame(viewport());
        let image = doc.render(&frame, 1.0);
        // Inherited from the svg's CSS; an attribute beats inheritance; an author rule beats the attribute.
        assert_eq!(image.pixel(15, 15), [0, 255, 0, 255]);
        assert_eq!(image.pixel(15, 45), [0, 0, 0, 255]);
        assert_eq!(image.pixel(15, 75), [255, 0, 0, 255]);
        // A stroke from CSS in `currentColor`, its width in user units, the inside unfilled.
        assert_eq!(image.pixel(5, 95), [0, 0, 255, 255]);
        assert_eq!(image.pixel(15, 105), [255, 255, 255, 255]);
        // Hovering restyles the stroke, a paint-only patch.
        let d = doc.element_by_id("d").unwrap();
        let damage = step(&mut doc, |doc| doc.set_hovered(User::FIRST, Some(d)));
        assert!(matches!(damage, Damage::Paint(_)), "{damage:?}");
        let rect = doc
            .tree()
            .children(d)
            .find(|&n| doc.tree().element(n).is_some())
            .unwrap();
        step(&mut doc, |doc| _ = doc.set_attr(rect, "stroke-width", Some("1")));
        let frame = doc.current().unwrap().clone();
        let image = doc.render(&frame, 1.0);
        assert_eq!(image.pixel(5, 95), [255, 0, 255, 255]);
    }

    const LAYOUT: &str = r#"<html><head><style>
        body { margin: 0; font-size: 14px }
        .row { display: flex; gap: 6px }
        .grid { display: grid; grid-template-columns: 1fr 2fr; gap: 4px }
        .big { font-size: 22px }
        .pad { padding: 12px }
        .gone { display: none }
        .flex { display: flex }
        .pre { white-space: pre }
        .center { text-align: center }
        .bold { font-weight: 700 }
        .tall { line-height: 30px }
        .right { justify-content: flex-end; width: 200px }
        .top { align-items: flex-start; height: 40px }
        .spread { justify-content: space-between }
        .col { flex-direction: column }
    </style></head><body>
        <p id="p">A paragraph long enough to wrap onto more than one line, with <span id="s">inline</span> text.</p>
        <div class="row" id="row"><span id="r1">one</span><span id="r2">two</span><div id="r3">three</div></div>
        <div class="grid" id="grid"><div id="g1">cell</div><div id="g2">another cell</div> <div id="g3">third</div></div>
        <div id="d"> </div>
        <button id="btn">Save</button>
    </body></html>"#;

    const CLIPS: &str = r##"<html><head><style>
        body { margin: 0 }
        .box { width: 40px; height: 40px; background: #ff0000 }
        .round { clip-path: circle(50%) }
        .corner { clip-path: polygon(0 0, 100% 0, 0 100%) }
        .cut { clip-path: url(#c) }
        .pic { display: block; width: 60px; height: 40px; color: #0000ff }
        .hot { fill: #ff8800 }
    </style></head><body>
        <svg width="0" height="0"><defs>
            <clipPath id="c"><rect id="cr" width="20" height="40"/><rect x="30" width="10" height="40"/></clipPath>
            <symbol id="s" viewBox="0 0 10 10"><rect id="sr" width="10" height="10" fill="currentColor"/></symbol>
            <rect id="p" width="20" height="20"/>
            <rect id="q" width="10" height="10" fill="#ff00ff"/>
        </defs></svg>
        <div class="box round" id="a"></div>
        <div class="box cut" id="b"></div>
        <svg class="pic" id="u" viewBox="0 0 60 40">
            <use href="#s" width="20" height="20"/>
            <use href="#p" x="20" fill="#00ff00"/>
            <use href="#q" x="45" y="5" fill="#00ff00"/>
            <use id="self" href="#self"/>
            <g opacity="0.5">
                <rect y="20" width="30" height="20" fill="#000"/>
                <rect x="10" y="20" width="30" height="20" fill="#000"/>
            </g>
            <g opacity="0.5" style="isolation: isolate">
                <rect x="42" y="20" width="10" height="20" fill="#000"/>
                <rect x="47" y="20" width="10" height="20" fill="#000"/>
            </g>
        </svg>
    </body></html>"##;

    #[test]
    fn clip_paths_and_uses_paint_and_patch() {
        let mut doc = Document::from_html("clips.html", CLIPS);
        doc.update(viewport());
        assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
        let frame = doc.frame(viewport());
        let image = doc.render(&frame, 1.0);
        let white = [255, 255, 255, 255];
        // `circle(50%)` of a 40 pixel square is the circle in it.
        assert_eq!(image.pixel(20, 20), [255, 0, 0, 255]);
        assert_eq!(image.pixel(2, 2), white, "outside the circle");
        // `url(#c)` is both its rects, in the box's pixels.
        assert_eq!(image.pixel(10, 60), [255, 0, 0, 255]);
        assert_eq!(image.pixel(25, 60), white, "between the clip's rects");
        assert_eq!(image.pixel(35, 60), [255, 0, 0, 255]);
        // A used symbol fills its viewport with the use's `currentColor`; a used rect takes the use's fill unless
        // it sets its own.
        assert_eq!(image.pixel(10, 90), [0, 0, 255, 255]);
        assert_eq!(image.pixel(30, 90), [0, 255, 0, 255]);
        assert_eq!(image.pixel(50, 90), [255, 0, 255, 255]);
        // A half-opaque group fades each rect, so where they overlap is darker; isolated, it's one layer, and
        // where they overlap is no darker.
        let gray = image.pixel(5, 110);
        assert!(gray[0] > 100 && gray[0] < 160, "{gray:?}");
        let both = image.pixel(20, 110);
        assert!(both[0] > 50 && both[0] < 80, "{both:?}");
        assert_eq!(image.pixel(44, 110), gray);
        assert_eq!(image.pixel(50, 110), gray);

        let id = |d: &Document, s| d.element_by_id(s).unwrap();
        let (a, c, cr, sr, p) = (
            id(&doc, "a"),
            id(&doc, "c"),
            id(&doc, "cr"),
            id(&doc, "sr"),
            id(&doc, "p"),
        );
        // Changes in the svg of definitions repaint what uses them in other svgs and boxes.
        step(&mut doc, |d| _ = d.set_attr(cr, "width", Some("30")));
        let d = step(&mut doc, |d| _ = d.set_attr(sr, "fill", Some("#ffff00")));
        assert!(matches!(d, Damage::Paint(_)), "{d:?}");
        step(&mut doc, |d| _ = d.set_class(p, "hot", true));
        step(&mut doc, |d| _ = d.set_attr(c, "id", Some("gone")));
        step(&mut doc, |d| _ = d.set_attr(c, "id", Some("c")));
        // A box's clip changes kind, and goes.
        step(&mut doc, |d| _ = d.set_class(a, "corner", true));
        step(&mut doc, |d| _ = d.set_class(a, "round", false));
        step(&mut doc, |d| _ = d.set_class(a, "corner", false));
        step(&mut doc, |d| _ = d.set_class(a, "round", true));
    }

    const MASKS: &str = r##"<html><head><style>
        body { margin: 0 }
        .box { width: 40px; height: 40px; background: #ff0000 }
        .fade { mask-image: linear-gradient(to right, black, transparent) }
        .solid { mask-image: linear-gradient(black, black) }
        .holes { mask: url(#m) }
        .pic { display: block; width: 60px; height: 40px }
    </style></head><body>
        <svg width="0" height="0"><defs>
            <mask id="m"><rect id="mr" width="20" height="40" fill="white"/></mask>
            <mask id="a" mask-type="alpha"><rect id="ar" x="30" width="30" height="40" fill="#000"/></mask>
        </defs></svg>
        <div class="box fade" id="f"></div>
        <div class="box holes" id="h"></div>
        <svg class="pic" viewBox="0 0 60 40">
            <g mask="url(#a)">
                <rect id="gr" width="60" height="40" fill="#00ff00"/>
                <circle cx="45" cy="20" r="5" fill="#0000ff"/>
            </g>
        </svg>
        <svg class="pic" viewBox="0 0 60 40">
            <g clip-path="inset(10px)"><rect x="10" width="40" height="40" fill="#000"/></g>
        </svg>
    </body></html>"##;

    #[test]
    fn masks_paint_and_patch() {
        let mut doc = Document::from_html("masks.html", MASKS);
        doc.update(viewport());
        assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
        let frame = doc.frame(viewport());
        let image = doc.render(&frame, 1.0);
        let white = [255, 255, 255, 255];
        // A gradient's alpha fades the box out to the right.
        let left = image.pixel(1, 20);
        assert!(left[1] < 20 && left[0] == 255, "{left:?}");
        let right = image.pixel(38, 20);
        assert!(right[1] > 230, "{right:?}");
        // A white rect in a luminance mask shows its part of the box, in the box's pixels.
        assert_eq!(image.pixel(10, 60), [255, 0, 0, 255]);
        assert_eq!(image.pixel(30, 60), white, "outside the mask's rect");
        // An alpha mask shows the group where its black rect is, its region the group's bounds and more.
        assert_eq!(image.pixel(50, 100), [0, 255, 0, 255]);
        assert_eq!(image.pixel(45, 100), [0, 0, 255, 255]);
        assert_eq!(image.pixel(10, 100), white);
        // A group's bounds are its children's, so a basic shape clips it.
        assert_eq!(image.pixel(30, 140), [0, 0, 0, 255]);
        assert_eq!(image.pixel(15, 140), white, "inset from the group's left");
        assert_eq!(image.pixel(30, 125), white, "inset from the group's top");

        let id = |d: &Document, s| d.element_by_id(s).unwrap();
        let (f, h, m, a, mr, gr) = (
            id(&doc, "f"),
            id(&doc, "h"),
            id(&doc, "m"),
            id(&doc, "a"),
            id(&doc, "mr"),
            id(&doc, "gr"),
        );
        // What a mask draws and what it masks change in place.
        let d = step(&mut doc, |d| _ = d.set_attr(mr, "width", Some("30")));
        assert!(matches!(d, Damage::Paint(_)), "{d:?}");
        let d = step(&mut doc, |d| _ = d.set_attr(gr, "fill", Some("#ffff00")));
        assert!(matches!(d, Damage::Paint(_)), "{d:?}");
        let d = step(&mut doc, |d| _ = d.set_class(f, "solid", true));
        assert!(matches!(d, Damage::Paint(_)), "{d:?}");
        // By luminance, its black rect hides everything.
        step(&mut doc, |d| _ = d.set_attr(a, "mask-type", Some("luminance")));
        // The group's bounds, and so the mask's region, change.
        step(&mut doc, |d| _ = d.set_attr(gr, "width", Some("20")));
        // A mask that goes, comes back, and changes kind.
        step(&mut doc, |d| _ = d.set_attr(m, "id", Some("gone")));
        step(&mut doc, |d| _ = d.set_attr(m, "id", Some("m")));
        step(&mut doc, |d| _ = d.set_class(f, "fade", false));
        step(&mut doc, |d| _ = d.set_class(h, "holes", false));
        step(&mut doc, |d| _ = d.set_class(h, "solid", true));
        step(&mut doc, |d| _ = d.set_class(f, "solid", false));
    }

    const SVG_TEXT: &str = r##"<html><head><style>
        body { margin: 0 }
        .pic { display: block; width: 200px; height: 100px }
    </style></head><body>
        <svg class="pic" viewBox="0 0 200 100">
            <defs><linearGradient id="g"><stop offset="0" stop-color="#f00"/><stop offset="1" stop-color="#00f"/>
            </linearGradient></defs>
            <text id="a" x="100" y="30" text-anchor="end" font-size="20" fill="#000">
                Left <tspan id="s" fill="#f00">Red</tspan></text>
            <text id="b" x="100" y="70" font-size="20" fill="url(#g)">Right</text>
        </svg>
    </body></html>"##;

    #[test]
    fn text_looks_for_an_svg_only_when_the_tree_has_one() {
        let mut doc = Document::from_html("plain.html", "<body><p>a</p></body>");
        assert!(!doc.has_svg);
        let body = doc.tree().children(doc.tree().root()).next().unwrap();
        doc.append_element(body, "svg");
        assert!(doc.has_svg, "an svg added later is found");
        assert!(Document::from_html("svg.html", SVG_TEXT).has_svg);
    }

    #[test]
    fn svg_text_paints_and_patches() {
        let mut doc = Document::from_html("text.html", SVG_TEXT);
        doc.update(viewport());
        assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
        let frame = doc.frame(viewport());
        let image = doc.render(&frame, 1.0);
        let any = |x0: u32, x1: u32, y0: u32, y1: u32, f: &dyn Fn([u8; 4]) -> bool| {
            (y0..y1).any(|y| (x0..x1).any(|x| f(image.pixel(x, y))))
        };
        let dark = |p: [u8; 4]| p[0] < 100 && p[1] < 100 && p[2] < 100;
        let red = |p: [u8; 4]| p[0] > 200 && p[1] < 80 && p[2] < 80;
        let colored = |p: [u8; 4]| p[1] < 120 && (p[0] > 120 || p[2] > 120);
        // Anchored at its end: all of it left of x = 100, the tspan in its own fill.
        assert!(any(0, 100, 12, 32, &dark));
        assert!(any(0, 100, 12, 32, &red));
        assert!(!any(102, 200, 8, 34, &|p| p != [255, 255, 255, 255]));
        // A gradient fill, from x = 100 on.
        assert!(any(100, 200, 52, 72, &colored));
        assert!(!any(0, 98, 48, 74, &|p| p != [255, 255, 255, 255]));

        let id = |d: &Document, s| d.element_by_id(s).unwrap();
        let (a, b, s) = (id(&doc, "a"), id(&doc, "b"), id(&doc, "s"));
        let word = doc.tree().children(b).next().unwrap();
        // A tspan's fill, and text inside an svg, repaint in place.
        let d = step(&mut doc, |d| _ = d.set_attr(s, "fill", Some("#00ff00")));
        assert!(matches!(d, Damage::Paint(_)), "{d:?}");
        let d = step(&mut doc, |d| _ = d.set_text(word, "Changed"));
        assert!(matches!(d, Damage::Paint(_)), "{d:?}");
        step(&mut doc, |d| _ = d.set_attr(a, "text-anchor", Some("middle")));
        step(&mut doc, |d| _ = d.set_attr(a, "font-size", Some("30")));
        step(&mut doc, |d| _ = d.set_attr(s, "x", Some("20")));
        step(&mut doc, |d| _ = d.set_attr(s, "dy", Some("-5")));
        // Turned, or stroked, text draws its outlines.
        step(&mut doc, |d| _ = d.set_attr(a, "transform", Some("rotate(10 100 30)")));
        step(&mut doc, |d| _ = d.set_attr(b, "stroke", Some("#000")));
        step(&mut doc, |d| _ = d.set_attr(b, "dominant-baseline", Some("central")));
        step(&mut doc, |d| _ = d.set_text(word, "   "));
        step(&mut doc, |d| _ = d.set_attr(s, "style", Some("display: none")));
    }

    /// A patch that redraws a run with more glyphs than its room puts them after the list's others, with room to
    /// grow, leaving the old ones in no run: when enough are, the list is built again, without them. A run that
    /// changes in number inside its room stays where it is.
    #[test]
    fn patches_leave_few_glyphs_in_no_run() {
        let html = r#"<html><head><style>
            body { margin: 0; font-size: 10px } p { white-space: nowrap; margin: 0 }
        </style></head><body><p id="t">x</p><p>Still</p></body></html>"#;
        let mut doc = Document::from_html("dead.html", html);
        doc.update(viewport());
        let t = doc.tree().children(doc.element_by_id("t").unwrap()).next().unwrap();
        let (mut patched, mut built) = (0, 0);
        let mut most = 0;
        for i in 0..80 {
            let text = "y".repeat(300 + i % 2);
            match step(&mut doc, |d| _ = d.set_text(t, &text)) {
                Damage::Paint(_) => patched += 1,
                Damage::Full | Damage::Splice(_) => built += 1,
                Damage::None => panic!("{i}: unchanged"),
            }
            most = most.max(doc.current().unwrap().display_list.glyphs.len());
        }
        assert!(patched == 80 && built == 0, "{patched} patched, {built} built");
        assert!(most < 1_000, "{most} glyphs at most");
        // Growing past its room again and again, it leaves enough behind to be built again.
        (patched, built, most) = (0, 0, 0);
        for i in 0..60 {
            let text = "y".repeat(400 + 200 * i);
            match step(&mut doc, |d| _ = d.set_text(t, &text)) {
                Damage::Paint(_) => patched += 1,
                Damage::Full | Damage::Splice(_) => built += 1,
                Damage::None => panic!("{i}: unchanged"),
            }
            most = most.max(doc.current().unwrap().display_list.glyphs.len());
        }
        assert!(patched > 40 && built >= 1, "{patched} patched, {built} built");
        assert!(most < 40_000, "{most} glyphs at most");
    }

    #[test]
    fn live_numbers_match_a_fresh_frame() {
        let mut html = String::from(
            r#"<html><head><style>
            .grid { display: grid; grid-template-columns: repeat(5, 1fr); gap: 2px 8px; padding: 8px }
            .n { text-align: right }
            </style></head><body><div class="grid">"#,
        );
        for i in 0..20 {
            html += &format!(r#"<span class="n">{i}.00</span>"#);
        }
        html += "</div></body></html>";
        let mut doc = Document::from_html("numbers.html", &html);
        doc.update(viewport());
        let span = doc.atoms.get("span").unwrap();
        let texts: Vec<NodeId> = doc
            .tree()
            .descendants(doc.tree().root())
            .filter(|&n| doc.tree().element(n).is_some_and(|e| e.tag == span))
            .map(|n| doc.tree().children(n).next().unwrap())
            .collect();
        // Every number changes every frame; they move nothing, but for the wide one, which widens its column.
        for frame in 1..6 {
            let d = step(&mut doc, |d| {
                for (k, &t) in texts.iter().enumerate() {
                    let v = ((k * 7919 + frame * 104_729) % 100_000) as f64 / 100.0;
                    let text = if frame == 3 && k == 7 {
                        "a wide 123456789012345678901234567890".to_string()
                    } else {
                        format!("{v:.2}")
                    };
                    d.set_text(t, &text);
                }
            });
            assert!(
                matches!(d, Damage::Paint(_)) || frame == 3 || frame == 4,
                "frame {frame}: {d:?}"
            );
        }
    }

    #[test]
    fn layout_updates_match_a_fresh_frame() {
        // On a page of automatic height, and of a set one, where what only texts move is read out in place.
        for auto_height in [true, false] {
            let mut doc = Document::from_html("layout.html", LAYOUT);
            let mut vp = Viewport {
                auto_height,
                ..viewport()
            };
            doc.update(vp);
            // Each change, updated and checked against a frame from scratch, in order: the kept tree carries
            // every earlier change into the next.
            type Change = Box<dyn Fn(&mut Document)>;
            let class = |el: &'static str, c: &'static str, on: bool| -> Change {
                Box::new(move |d: &mut Document| {
                    let n = d.element_by_id(el).unwrap();
                    d.set_class(n, c, on);
                })
            };
            let text = |el: &'static str, t: &'static str| -> Change {
                Box::new(move |d: &mut Document| {
                    let n = d.tree().children(d.element_by_id(el).unwrap()).next().unwrap();
                    d.set_text(n, t);
                })
            };
            let changes: Vec<(&str, Change)> = vec![
                ("bigger inline", class("s", "big", true)),
                ("bigger owner", class("p", "big", true)),
                ("padding", class("row", "pad", true)),
                ("longer text", text("r1", "one, and then some more words")),
                ("shorter text", text("r1", "1")),
                ("text in a span", text("s", "a much longer inline span of text")),
                ("bold flex item", class("r3", "bold", true)),
                ("centered", class("p", "center", true)),
                ("line height", class("p", "tall", true)),
                ("pre", class("p", "pre", true)),
                ("not pre", class("p", "pre", false)),
                ("hidden", class("g2", "gone", true)),
                ("shown", class("g2", "gone", false)),
                (
                    "grid item text",
                    text("g1", "a cell with text that wraps in its column"),
                ),
                ("display flex", class("p", "flex", true)),
                ("display block", class("p", "flex", false)),
                ("whitespace only", text("r1", "  ")),
                ("text again", text("r1", "back")),
                ("text from nothing", text("d", "now it has text")),
                ("smaller inline", class("s", "big", false)),
                // A button's label, laid out as the button: moved by its alignment, and laid out as a flex item
                // again when its alignment can't be.
                (
                    "button label",
                    text("btn", "a much longer label for the button, long enough to wrap"),
                ),
                ("button right", class("btn", "right", true)),
                ("button top", class("btn", "top", true)),
                ("button spread", class("btn", "spread", true)),
                ("button unspread", class("btn", "spread", false)),
                ("button column", class("btn", "col", true)),
                ("button row", class("btn", "col", false)),
                ("button short", text("btn", "OK")),
            ];
            let mut patched = 0;
            for (what, change) in changes {
                change(&mut doc);
                patched += matches!(doc.update(vp), Damage::Paint(_)) as u32;
                let live = doc.current().unwrap().display_list.clone();
                // The layout too, read out into the buffers of the one before.
                let live_boxes = doc.dump_json(doc.current().unwrap());
                let fresh = doc.frame(vp);
                assert_eq!(live_boxes, doc.dump_json(&fresh), "after {what} ({auto_height})");
                let fresh = fresh.display_list;
                assert_eq!(live, fresh, "after {what} ({auto_height})");
                // And at another width, without a change.
                vp.width = if vp.width == 800.0 { 333.0 } else { 800.0 };
                doc.update(vp);
                let live = doc.current().unwrap().display_list.clone();
                assert_eq!(
                    live,
                    doc.frame(vp).display_list,
                    "after {what}, resized ({auto_height})"
                );
            }
            // On a page this small most changes move most of it, but text that keeps its line and a flex item that
            // grows are patched.
            assert!(patched >= 4, "{patched} patched");
        }
    }

    #[test]
    fn hovering_every_element_of_the_examples_matches_a_fresh_frame() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            // The stress page's thousands of tiles are all alike, and a fresh frame for each would take minutes.
            if path.extension().is_none_or(|e| e != "html") || path.ends_with("stress.html") {
                continue;
            }
            let mut doc = Document::open(&path).unwrap();
            doc.update(viewport());
            let elements: Vec<NodeId> = doc
                .tree()
                .descendants(doc.tree().root())
                .filter(|&n| doc.tree().element(n).is_some())
                .collect();
            let mut patched = 0;
            for &n in &elements {
                let d = step(&mut doc, |d| d.set_hovered(User::FIRST, Some(n)));
                patched += usize::from(matches!(d, Damage::Paint(_)));
                // And pressing it.
                step(&mut doc, |d| _ = d.set_state(n, ElementState::ACTIVE, true));
                step(&mut doc, |d| _ = d.set_state(n, ElementState::ACTIVE, false));
            }
            assert!(patched > 0, "{}: no hover was a paint-only update", path.display());
        }
    }

    #[test]
    fn hit_testing_finds_the_innermost_box() {
        let mut doc = Document::from_html("live.html", LIVE);
        assert_eq!(doc.hit_test(10.0, 10.0), None);
        doc.update(viewport());
        let p = doc.element_by_id("t").unwrap();
        let r = doc.current().unwrap().layout.box_of(p).unwrap().rect;
        assert_eq!(doc.hit_test(r.x + 1.0, r.y + 1.0), Some(p));
        let a = doc.element_by_id("a").unwrap();
        let ra = doc.current().unwrap().layout.box_of(a).unwrap().rect;
        assert_eq!(doc.hit_test(ra.x + 1.0, ra.y + 1.0), Some(a));
    }

    #[test]
    fn hit_testing_follows_transforms() {
        let mut doc = Document::from_html(
            "t.html",
            r#"<body style="margin: 0"><div id="bar" style="margin: 100px; width: 100px; height: 10px;
                transform: rotate(90deg)"><div id="in" style="width: 10px; height: 10px"></div></div></body>"#,
        );
        doc.update(viewport());
        let bar = doc.element_by_id("bar").unwrap();
        // Laid out across 100..200 at y 100..110, drawn turned about its center (150, 105): down 55..155 at x
        // 145..155.
        assert_ne!(doc.hit_test(190.0, 105.0), Some(bar));
        assert_eq!(doc.hit_test(150.0, 80.0), Some(bar));
        assert_eq!(doc.hit_test(150.0, 150.0), Some(bar));
        // Its child is at its left end, which turned to the top.
        let child = doc.element_by_id("in").unwrap();
        assert_eq!(doc.hit_test(150.0, 60.0), Some(child));
    }

    #[test]
    fn dump_lists_boxes_and_text() {
        let mut doc = Document::from_html("p.html", r#"<body style="margin: 0"><p class="x">Hi</p></body>"#);
        let frame = doc.frame(viewport());
        let text = doc.dump(&frame);
        assert!(text.contains("p.x 0,16 800x"), "{text}");
        assert!(text.contains("\"Hi\""), "{text}");
        assert!(
            doc.dump_json(&frame)
                .contains("\"tag\":\"p\",\"id\":null,\"classes\":[\"x\"]")
        );
    }

    #[test]
    fn svg_roots_are_each_nodes_svg_root() {
        let doc = Document::from_html(
            "svg.html",
            r#"<body><div><p>a</p><svg id="o"><g><svg id="i"><rect/></svg><circle/></g></svg><span>b</span></div>
            <svg id="s"><rect/></svg><p>c</p></body>"#,
        );
        let (tree, atoms) = (&doc.tree, &doc.atoms);
        let svg = atoms.get("svg").unwrap();
        let all: Vec<NodeId> = tree.descendants(tree.root()).collect();
        // In document order, in reverse, every other node, and each alone.
        let mut orders = vec![
            all.clone(),
            all.iter().rev().copied().collect(),
            all.iter().step_by(2).copied().collect(),
        ];
        orders.extend(all.iter().map(|&n| vec![n]));
        let mut path = Vec::new();
        for nodes in orders {
            let mut got = Vec::new();
            svg_roots(tree, svg, &nodes, &mut path, &mut got);
            let want: Vec<NodeId> = nodes.iter().filter_map(|&n| svg_root(tree, atoms, n)).collect();
            assert_eq!(got, want);
        }
    }
}
