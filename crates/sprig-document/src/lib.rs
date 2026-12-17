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
//! To see where an update's time goes, turn on [`Document::set_update_timing`]: [`Document::update_timings`]
//! then splits the last update into style, animate, layout and paint ([`UpdateTimings`]). They all run on the
//! thread that updates the document, sprig-host's page thread; recording the frame's delta for a render thread,
//! and the renderer's upload and draw, come after. A pipelined frame costs about the slowest thread's time, so
//! the split says what moving work off the page thread could save.
//!
//! `lottie` elements play Lottie animations by the document's clock: [`Document::set_animation`] (or
//! [`Document::open`]) loads them, [`Document::set_time`] moves the clock, and [`Document::update`] repaints
//! what moved, as for any other change. Each element plays on its own: [`Document::pause_lottie`],
//! [`Document::play_lottie_marker`] and the rest pause it, seek, change its speed or play a stretch of it.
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

pub use classes::{ClassError, ClassId};
pub use density::{DensitySource, InputDistances, ScreenDensity, edid_size_mm};
pub use domain::FocusDomain;
pub use drag::{Drag, DragData, DragItem, DragKind, DragSource};
pub use edit::{EditError, Template};
pub use effect_inputs::EffectInputError;
pub use events::{
    AnimationEvent, AnimationEventKind, Event, EventCursor, EventKind, TransitionEvent, TransitionEventKind,
};
pub use field::{Capitalize, EnterKey, InputMode, KeyboardMode, Selection, TextInputHints};
pub use focus::{FocusFrom, Key, KeyOutcome, User};
pub use input::{
    Button, Clipboard, Gesture, Input, KeyEvent, Modifiers, PadAxis, PadButton, Pointer, PointerKind, Response,
    TextInput, WHEEL_LINE,
};
pub use property::PropertyError;
pub use scaled::{ListChange, ScaledList};
pub use sprig_dom::{CodeSite, Diagnostic, ElementState, NodeId, Severity, SiteId, SourceId, Sources, Span};
pub use sprig_jobs::{Jobs, Pool, Serial};
pub use sprig_layout::{BoxLayout, Item, LayoutResult, Layouter, Rect, Viewport};
pub use sprig_paint::cpu::Image;
pub use sprig_paint::sprig_image;
pub use sprig_paint::{Cmd, DisplayList, Fallback, FrameDelta, Mirror, RRect, Splice, Translate};
pub use sprig_style::media::{
    ColorScheme, Environment as MediaEnvironment, InputCapabilities as MediaInput, PointerAccuracy,
    Preferences as MediaPreferences, Resolution as MediaResolution,
};
pub use sprig_style::{ComputedStyle, Origin, Styles, spec_json};
pub use sprig_text::{FaceInfo, GlyphSource, Glyphs, TextEngine};
pub use timing::UpdateTimings;
pub use typeahead::TypeAhead;
pub use virtual_list::{Row, VirtualList, VirtualListError};

mod animate;
mod capture;
pub use capture::{CapturedDeclaration, CapturedDetail, CapturedElement, NO_ELEMENT, PageCapture};
mod classes;
mod clock;
mod containers;
mod controls;
mod density;
mod discrete;
mod domain;
mod drag;
mod dropdown;
mod dump;
mod edit;
mod effect_inputs;
#[cfg(feature = "event-trace")]
mod event_trace;
mod events;
mod transition_events;
#[cfg(feature = "event-trace")]
pub use event_trace::{EventTrace, TRACE_CAPACITY, TraceEvent, TraceRecord, TraceSnapshot};
mod extent;
mod field;
mod focus;
mod generated;
mod history;
pub use history::{CAUSE_CAPACITY, FrameRecord, HISTORY_CAPACITY, PaintPath, RenderNote, RestyleCause, UpdateDetail};
#[cfg(feature = "inspect")]
pub mod inspect;
#[cfg(feature = "inspect")]
pub use sprig_style::cascade::inspect::{
    CascadeDeclaration, CascadeReport, CascadeStatus, CascadeTarget, DeclarationSite, PropertySource, PropertyStep,
    PropertyTrace,
};
mod geometry;
mod hit;
mod input;
mod keep;
mod navigation;
mod open;
mod playback;
mod preferences;
mod property;
mod scaled;
mod select;
mod stylesheet;
mod svg;
mod svg_image;
mod timing;
mod transition;
mod tree;
mod typeahead;
mod update;
mod virtual_list;

use svg::*;
use timing::{Stage, Stopwatch, Total};
use transition::*;
use tree::*;

use extent::Extent;
use sprig_dom::{Atom, Atoms, Attr, NodeKind, StyleLink, Tree, diag, json};
use sprig_hash::FastMap;
use sprig_paint::lottie::Animation;
use sprig_paint::{Media, PaintIndex, ParamRamp, Playing};
use sprig_style::computed::{PointerEvents, Visibility};
use sprig_style::props::Decl;
use sprig_style::transition::{Animatable, AnimatedValue, AnimatedValues, Ops, Track, transform_pair};
use sprig_style::values::BgImage;
use sprig_style::{
    CascadeInput, Feature, RestyleRoot, RuleIndex, SharedSheet, StyleSheet, USER_AGENT_CSS, parse_sheet_shared,
};

/// A style sheet's name and the diagnostics parsing it produced.
struct SheetInfo {
    name: String,
    owner: Option<NodeId>,
    diagnostics: Vec<Diagnostic>,
    media_diagnostics: Vec<Diagnostic>,
    /// The parse other documents with the same sheet share, kept while the sheet is in use.
    shared: Option<Arc<SharedSheet>>,
}

/// A page: markup, style sheets and fonts.
pub struct Document {
    #[cfg(feature = "inspect")]
    motion_captures: inspect::triggers::Captures,
    /// Identity for document-scoped typed handles; moving the document preserves it.
    handle_scope: u64,
    media_preferences: MediaPreferences,
    media_input: MediaInput,
    media_resolution: MediaResolution,
    sources: Sources,
    atoms: Atoms,
    tree: Tree,
    page: SourceId,
    parse_diagnostics: Vec<Diagnostic>,
    /// The user-agent sheet first, then markup-owned sheets in tree order, then host-added sheets.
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
    generated_context: generated::ContextState,
    /// What an attribute change restyles for, kept for the next.
    features: Vec<Feature>,
    /// Each user's pointer and focus.
    users: focus::Users,
    /// The users whose focus a nav-* route granted (bit `user.index()`), which may be on an element outside the
    /// Tab order. One mask, so an update with none of them checks nothing.
    navigation_focus: u8,
    /// The focus domain the document shares its users' focus in, if any.
    domain: Option<domain::Membership>,
    /// The text fields, and each user's editing and on-screen keyboard.
    fields: field::Fields,
    /// The checkboxes, radio buttons and sliders.
    controls: controls::Controls,
    selects: dropdown::Selects,
    /// Each user's pointers, gamepad and the rest of their input.
    input: input::InputState,
    /// What input did, while it's logged.
    events: events::EventLog,
    /// Drags going on, and what was dropped: see [`Document::drag`].
    drags: drag::Drags,
    density: density::Density,
    /// The keyframe animations' state between updates.
    animating: animate::Animating,
    /// The custom properties the host registered (see [`Document::register_property`]).
    registered: Arc<[Arc<sprig_style::property::Registration>]>,
    /// Each user's selection on the page, outside text fields.
    selections: select::Selections,
    /// The system's clipboard, when the host plugged it in.
    clipboard: Option<Box<dyn Clipboard>>,
    /// Whether updates time their stages, and the last one's times.
    timing: timing::Timing,
    history: history::History,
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
    /// Of `nodes`, those restyled in their colors alone, in order, when nothing else moved or changed them.
    recolored: Vec<NodeId>,
    /// Of `nodes`, those only translated (or moved by a transform animation paint follows), in order.
    only_moved: Vec<NodeId>,
    texts: Vec<usize>,
    changes: Vec<sprig_style::StyleChange>,
    /// For [`svg_roots`].
    path: Vec<(NodeId, Option<NodeId>)>,
    /// For [`Document::set_time`]: which of the display list's tracks a painted command draws with.
    tied: Vec<bool>,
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
        self.recolored.clear();
        self.only_moved.clear();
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
fn natural_size(sprite: &sprig_paint::Sprite) -> (f32, f32) {
    sprite.natural_size()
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
    /// color may have changed too, and when it changed alone there are no ranges). A range can take in a few unchanged transform commands between two that
    /// changed (the end of one group and the start of the next), to join them.
    Paint(Vec<Range<usize>>),
    /// Commands were taken out of the list and others put in (a scroll container's children sliding into and out
    /// of view, a background that shows on hover), and some changed in place: a renderer that kept the list before draws only what was added (see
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

#[cfg(test)]
mod tests;
