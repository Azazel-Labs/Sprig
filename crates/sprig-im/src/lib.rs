//! Immediate mode for Sprig: build the UI from Rust code every frame, as with Dear ImGui, and get a styled HTML
//! page out of it.
//!
//! ```
//! use sprig_document::{Document, Viewport};
//! use sprig_im::Context;
//!
//! let mut doc = Document::from_html("app.html", "<body><div id=ui></div></body>");
//! let root = doc.element_by_id("ui").unwrap();
//! let mut im = Context::mount(&mut doc, root).unwrap();
//! let (mut volume, mut vsync, mut clicks) = (0.5, true, 0);
//! // Each frame: the host passes input to `doc.input`, then builds.
//! im.frame(&mut doc, |ui| {
//!     ui.window("Settings", |ui| {
//!         ui.text(format_args!("clicked {clicks} times"));
//!         if ui.button("Click").clicked() {
//!             clicks += 1;
//!         }
//!         ui.checkbox("Vsync", &mut vsync);
//!         ui.slider("Volume", &mut volume, 0.0..=1.0);
//!     });
//! });
//! doc.update(Viewport { width: 800.0, height: 600.0, auto_height: false });
//! ```
//!
//! There's no retained widget tree to keep in step with: a [`Context`] keeps one element per widget and only
//! changes what changed since the last frame, so the page's own incremental pipeline does the rest. A frame that
//! builds the same UI changes nothing, and the next update is [`sprig_document::Damage::None`]; a label that
//! changes is a text edit (repainted, not laid out again).
//!
//! # Ids
//!
//! A widget is matched to last frame's by an id, as in Dear ImGui: a button, a checkbox, a window and the
//! others with a label take theirs from the label and the container they're in (`"Save##2"` shows "Save" and is
//! told apart from another "Save"; `"Retry###retry"` takes its id from what follows `###` only, so its label can
//! change). Text, separators, progress bars and the other widgets without a label count by kind in their
//! container. [`Ui::id`] sets the next widget's id, and [`Ui::scope`] the ids of everything built inside it: give
//! each row of a list a scope keyed by the item, so a row's state follows its item when the list is reordered.
//! Two widgets with the same id in one container are reported with [`Context::problems`], at the line that
//! built the second.
//!
//! # Styles
//!
//! Every widget is a plain element with an `im-` class (`im-button`, `im-window`, `im-slider`...), styled by the
//! default theme ([`THEME`]), which the page restyles with CSS: one more class or an id outranks it
//! (`#ui .im-button`), and the colors are custom properties on the container (`--im-accent` and the rest).
//! [`Ui::class`] puts classes of the page's own on the next widget.

use std::fmt::{Display, Write as _};
use std::hash::Hasher as _;
use std::ops::RangeInclusive;
use std::panic::Location;
use std::sync::Arc;

use sprig_document::{AnimationEvent, Document, EditError, ElementState, Event, EventKind, NodeId, Template};
use sprig_hash::{FastHasher, FastMap, Packed};

#[cfg(test)]
mod tests;

/// The default theme: dark, with rounded corners and quick hover transitions. [`Context::mount`] adds it to the
/// page as the style sheet named `sprig-im`; replace it with [`Document::set_stylesheet`] under that name.
pub const THEME: &str = include_str!("theme.css");

/// The kinds of widget, each with its template.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// The container the context was mounted on.
    Root,
    Text,
    Button,
    Check,
    Radio,
    Slider,
    Progress,
    Input,
    Separator,
    Space,
    Row,
    Grid,
    Group,
    Window,
    Collapse,
    Tree,
    Plot,
    Html,
}

const KINDS: usize = 18;

/// Where a widget's parts are in its template, as child indices from its element.
#[derive(Clone, Copy, Default)]
struct Paths {
    /// The text node its label is drawn with.
    label: Option<&'static [u8]>,
    /// The element its children go in (a container's), or its text field.
    body: Option<&'static [u8]>,
    /// The text node its value is drawn with.
    value: Option<&'static [u8]>,
    /// What draws its amount: a slider's or progress bar's fill, a plot's line.
    fill: Option<&'static [u8]>,
    /// What moves with a slider's value.
    rail: Option<&'static [u8]>,
    /// The part a press on is the widget's to act on: a slider's track, a window's title bar, a collapsing
    /// section's header.
    handle: Option<&'static [u8]>,
}

/// Each kind's markup and where its parts are.
fn template_of(kind: Kind) -> (&'static str, Paths) {
    const SELF: &[u8] = &[];
    let none = Paths::default();
    match kind {
        Kind::Root => ("", none),
        Kind::Text => (
            r#"<p class="im-text">_</p>"#,
            Paths {
                label: Some(&[0]),
                ..none
            },
        ),
        Kind::Button => (
            r#"<button class="im-button">_</button>"#,
            Paths {
                label: Some(&[0]),
                ..none
            },
        ),
        Kind::Check => (
            r#"<button class="im-check"><span class="im-box"></span><span class="im-label">_</span></button>"#,
            Paths {
                label: Some(&[1, 0]),
                ..none
            },
        ),
        Kind::Radio => (
            r#"<button class="im-radio"><span class="im-box"></span><span class="im-label">_</span></button>"#,
            Paths {
                label: Some(&[1, 0]),
                ..none
            },
        ),
        Kind::Slider => (
            concat!(
                r#"<div class="im-slider"><div class="im-track"><div class="im-fill"></div>"#,
                r#"<div class="im-rail"><div class="im-knob"></div></div><span class="im-value">_</span></div>"#,
                r#"<span class="im-label">_</span></div>"#
            ),
            Paths {
                label: Some(&[1, 0]),
                value: Some(&[0, 2, 0]),
                fill: Some(&[0, 0]),
                rail: Some(&[0, 1]),
                handle: Some(&[0]),
                ..none
            },
        ),
        Kind::Progress => (
            r#"<div class="im-progress"><div class="im-track"><div class="im-fill"></div><span class="im-value">_</span></div></div>"#,
            Paths {
                value: Some(&[0, 1, 0]),
                fill: Some(&[0, 0]),
                ..none
            },
        ),
        Kind::Input => (
            r#"<div class="im-field"><input class="im-input"><span class="im-label">_</span></div>"#,
            Paths {
                label: Some(&[1, 0]),
                body: Some(&[0]),
                ..none
            },
        ),
        Kind::Separator => (r#"<div class="im-sep"></div>"#, none),
        Kind::Space => (r#"<div class="im-space"></div>"#, none),
        Kind::Row => (
            r#"<div class="im-row"></div>"#,
            Paths {
                body: Some(SELF),
                ..none
            },
        ),
        Kind::Grid => (
            r#"<div class="im-grid"></div>"#,
            Paths {
                body: Some(SELF),
                ..none
            },
        ),
        Kind::Group => (
            r#"<div class="im-group"></div>"#,
            Paths {
                body: Some(SELF),
                ..none
            },
        ),
        Kind::Window => (
            r#"<section class="im-window"><header class="im-title">_</header><div class="im-body"></div></section>"#,
            Paths {
                label: Some(&[0, 0]),
                body: Some(&[1]),
                handle: Some(&[0]),
                ..none
            },
        ),
        Kind::Collapse | Kind::Tree => (
            if kind == Kind::Tree {
                concat!(
                    r#"<div class="im-collapse im-tree"><button class="im-head"><span class="im-arrow"></span>"#,
                    r#"<span class="im-label">_</span></button><div class="im-content"></div></div>"#
                )
            } else {
                concat!(
                    r#"<div class="im-collapse"><button class="im-head"><span class="im-arrow"></span>"#,
                    r#"<span class="im-label">_</span></button><div class="im-content"></div></div>"#
                )
            },
            Paths {
                label: Some(&[0, 1, 0]),
                body: Some(&[1]),
                handle: Some(&[0]),
                ..none
            },
        ),
        Kind::Plot => (
            concat!(
                r#"<div class="im-plot"><svg class="im-chart" viewBox="0 0 100 32" preserveAspectRatio="none">"#,
                r#"<polyline points=""></polyline></svg><span class="im-label">_</span></div>"#
            ),
            Paths {
                label: Some(&[1, 0]),
                fill: Some(&[0, 0]),
                ..none
            },
        ),
        Kind::Html => (
            r#"<div class="im-html"></div>"#,
            Paths {
                body: Some(SELF),
                ..none
            },
        ),
    }
}

const ALL: [Kind; KINDS] = [
    Kind::Root,
    Kind::Text,
    Kind::Button,
    Kind::Check,
    Kind::Radio,
    Kind::Slider,
    Kind::Progress,
    Kind::Input,
    Kind::Separator,
    Kind::Space,
    Kind::Row,
    Kind::Grid,
    Kind::Group,
    Kind::Window,
    Kind::Collapse,
    Kind::Tree,
    Kind::Plot,
    Kind::Html,
];

/// What a widget's part a node is, for the input that lands on it.
const WHOLE: u8 = 0;
const HANDLE: u8 = 1;

/// What input did to a widget since the last frame.
#[derive(Clone, Copy, Debug, Default)]
struct Input {
    clicks: u16,
    /// Where a press on its handle went down.
    press: Option<(f32, f32)>,
    /// Where the pointer last was while dragging what it pressed.
    drag: Option<(f32, f32)>,
    released: bool,
    edited: bool,
    submitted: bool,
}

/// One widget: its element and its parts, its place among its container's widgets, and what it last showed.
#[derive(Debug)]
struct Slot {
    id: u64,
    kind: Kind,
    node: NodeId,
    label: Option<NodeId>,
    body: Option<NodeId>,
    value: Option<NodeId>,
    fill: Option<NodeId>,
    rail: Option<NodeId>,
    handle: Option<NodeId>,
    /// The container it's in (a slot's index), and its place among the container's widgets last frame.
    parent: u32,
    index: u32,
    /// The last frame it was built in.
    seen: u64,
    /// The widgets in it last frame, in order (a container's).
    children: Kids,
    /// The page's classes on it, from [`Ui::class`]: their entry in [`ClassSets`], or [`NO_CLASSES`].
    classes: u32,
    /// What it last showed, to change only what changes: a checkbox's state, a slider's place, a grid's columns.
    shown: f32,
    /// A hash of the markup or points it last showed.
    shown_hash: u64,
    /// Whether a press on its handle is held.
    held: bool,
    input: Input,
}

/// What a widget's container is building.
struct Open {
    slot: u32,
    /// The next of last frame's widgets in the container not yet matched or passed.
    cursor: usize,
    /// The element of the widget placed last: the next goes after it.
    last: Option<NodeId>,
    /// The widgets built in it this frame, in order.
    next: Kids,
    /// What ids in it are made from.
    seed: u64,
    /// How many of each kind without a label it has had: their ids.
    ordinals: [u16; KINDS],
}

/// State kept for an id between frames, while its widget isn't built too: whether a collapsing section is open,
/// where a window is.
#[derive(Clone, Copy, Debug, Default)]
struct Stored {
    open: bool,
    pos: (f32, f32),
    /// Where a window's drag went down, and where the window was then.
    grab: Option<((f32, f32), (f32, f32))>,
}

/// Something wrong in how the UI was built, at the line that did it.
#[derive(Clone, Debug)]
pub struct Problem {
    pub message: String,
    pub location: &'static Location<'static>,
}

impl Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.location, self.message)
    }
}

/// What a widget did this frame.
#[derive(Clone, Copy, Debug)]
pub struct Response {
    node: NodeId,
    clicked: bool,
    changed: bool,
    hovered: bool,
    held: bool,
    submitted: bool,
}

impl Response {
    /// The widget's element: style it, scroll to it, or read its place with
    /// [`Document::element_rect`].
    pub fn node(&self) -> NodeId {
        self.node
    }

    /// It was activated: clicked, or Enter, Space or a gamepad's button on it.
    pub fn clicked(&self) -> bool {
        self.clicked
    }

    /// The value it edits changed, from input.
    pub fn changed(&self) -> bool {
        self.changed
    }

    /// A pointer is over it.
    pub fn hovered(&self) -> bool {
        self.hovered
    }

    /// A press on it is held: a slider being dragged.
    pub fn held(&self) -> bool {
        self.held
    }

    /// Enter in its text field.
    pub fn submitted(&self) -> bool {
        self.submitted
    }
}

/// The slot of the container the context is mounted on.
const ROOT: u32 = 0;
const ROOT_SEED: u64 = 0x5e1d_0f1a_17e5_3a11;

/// An immediate-mode UI mounted on an element of a page: [`Context::frame`] builds it.
pub struct Context {
    templates: Vec<Option<(Template, Paths)>>,
    slots: Vec<Slot>,
    free: Vec<u32>,
    by_id: FastMap<u64, u32>,
    /// Each widget's element and handle, and which they are.
    by_node: FastMap<NodeId, (u32, u8)>,
    stack: Vec<Open>,
    /// The memory of lists of widgets let go of, for a container that outgrows the room [`Kids`] has in place.
    pool: Vec<Vec<u32>>,
    frame: u64,
    events: Vec<Event>,
    /// The page's animation events taken at the start of the frame.
    animations: Vec<AnimationEvent>,
    /// The slots input landed on, to clear for the next frame.
    touched: Vec<u32>,
    state: FastMap<u64, Stored>,
    windows: u32,
    problems: Vec<Problem>,
    scratch: String,
    class_sets: ClassSets,
    pending_classes: String,
    pending_id: Option<u64>,
    pending_open: bool,
}

impl Context {
    /// Mounts an immediate-mode UI on element `root`: its children are the context's from now on (any it has
    /// are removed). Adds [`THEME`] to the page and turns its event log on ([`Document::set_event_log`]): the
    /// context drains it each frame.
    pub fn mount(doc: &mut Document, root: NodeId) -> Result<Context, EditError> {
        if doc.tree().element(root).is_none() {
            return Err(EditError::Stale);
        }
        let kids: Vec<NodeId> = doc.tree().children(root).collect();
        for k in kids {
            doc.remove(k)?;
        }
        doc.set_class(root, "im-root", true);
        doc.set_stylesheet("sprig-im", THEME);
        doc.set_event_log(true);
        let mut templates = Vec::with_capacity(KINDS);
        for kind in ALL {
            let (html, paths) = template_of(kind);
            templates.push(match kind {
                Kind::Root => None,
                _ => Some((doc.template(html)?, paths)),
            });
        }
        let root_slot = Slot {
            id: ROOT_SEED,
            kind: Kind::Root,
            node: root,
            label: None,
            body: Some(root),
            value: None,
            fill: None,
            rail: None,
            handle: None,
            parent: ROOT,
            index: 0,
            seen: 0,
            children: Kids::Empty,
            classes: NO_CLASSES,
            shown: f32::NAN,
            shown_hash: 0,
            held: false,
            input: Input::default(),
        };
        Ok(Context {
            templates,
            slots: vec![root_slot],
            free: Vec::new(),
            by_id: FastMap::default(),
            by_node: FastMap::default(),
            stack: Vec::new(),
            pool: Vec::new(),
            frame: 0,
            events: Vec::new(),
            animations: Vec::new(),
            touched: Vec::new(),
            state: FastMap::default(),
            windows: 0,
            problems: Vec::new(),
            scratch: String::new(),
            class_sets: ClassSets::default(),
            pending_classes: String::new(),
            pending_id: None,
            pending_open: false,
        })
    }

    /// Builds a frame of the UI: `build` calls a widget for each that's shown, in order, and the page is changed
    /// to match. Input passed to the document since the last frame is what the widgets' [`Response`]s report.
    /// Update the document after.
    pub fn frame<R>(&mut self, doc: &mut Document, build: impl FnOnce(&mut Ui<'_>) -> R) -> R {
        self.frame += 1;
        self.problems.clear();
        self.take_input(doc);
        self.open(ROOT);
        let mut ui = Ui { cx: self, doc };
        let r = build(&mut ui);
        ui.cx.close(ui.doc);
        r
    }

    /// Where the page's keyframe animations got to in the updates before this frame (see
    /// [`Document::drain_animation_events`]), which the context takes at the start of each frame, since it keeps
    /// the document's event log on.
    pub fn animation_events(&self) -> &[AnimationEvent] {
        &self.animations
    }

    /// What was wrong in how the last frame was built.
    pub fn problems(&self) -> &[Problem] {
        &self.problems
    }

    /// How many widgets the UI has.
    pub fn len(&self) -> usize {
        self.slots.len() - 1 - self.free.len()
    }

    /// Whether the UI has no widgets.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Takes the input logged since the last frame to the widgets it landed on.
    fn take_input(&mut self, doc: &mut Document) {
        for s in self.touched.drain(..) {
            if let Some(slot) = self.slots.get_mut(s as usize) {
                slot.input = Input::default();
            }
        }
        self.animations.clear();
        doc.drain_animation_events(&mut self.animations);
        doc.drain_events(&mut self.events);
        for e in self.events.drain(..) {
            let mut at = Some(e.node);
            let found = loop {
                let Some(n) = at else { break None };
                if let Some(&hit) = self.by_node.get(&n) {
                    break Some(hit);
                }
                at = doc.tree().get(n).and_then(|n| n.parent());
            };
            let Some((s, part)) = found else { continue };
            let slot = &mut self.slots[s as usize];
            let i = &mut slot.input;
            match e.kind {
                EventKind::Activated => i.clicks += 1,
                EventKind::Edited => i.edited = true,
                EventKind::Submitted => i.submitted = true,
                EventKind::Press { x, y } if part == HANDLE => {
                    slot.held = true;
                    i.press = Some((x, y));
                }
                EventKind::Drag { x, y } if slot.held => i.drag = Some((x, y)),
                EventKind::Release if slot.held => {
                    slot.held = false;
                    i.released = true;
                }
                _ => continue,
            }
            self.touched.push(s);
        }
    }

    fn open(&mut self, slot: u32) {
        self.stack.push(Open {
            slot,
            cursor: 0,
            last: None,
            next: Kids::Empty,
            seed: self.slots[slot as usize].id,
            ordinals: [0; KINDS],
        });
    }

    /// Ends the container being built: last frame's widgets in it that weren't built this frame are removed.
    fn close(&mut self, doc: &mut Document) {
        let o = self.stack.pop().expect("a container is open");
        let old = std::mem::take(&mut self.slots[o.slot as usize].children);
        for &s in &old {
            if self.slots[s as usize].seen != self.frame {
                self.forget(doc, s, true);
            }
        }
        for (i, &s) in o.next.iter().enumerate() {
            self.slots[s as usize].index = i as u32;
        }
        self.slots[o.slot as usize].children = o.next;
        self.keep(old);
    }

    /// Keeps the memory of list `kids`, if it has any, to use again.
    fn keep(&mut self, kids: Kids) {
        if let Kids::Many(mut v) = kids {
            v.clear();
            self.pool.push(v);
        }
    }

    /// Removes widget `s` and the ones in it (and its element, when `remove`).
    fn forget(&mut self, doc: &mut Document, s: u32, remove: bool) {
        let slot = &mut self.slots[s as usize];
        let node = slot.node;
        let handle = slot.handle;
        let id = slot.id;
        let children = std::mem::take(&mut slot.children);
        slot.kind = Kind::Root;
        slot.seen = 0;
        slot.held = false;
        let classes = std::mem::replace(&mut slot.classes, NO_CLASSES);
        self.class_sets.release(classes);
        if remove {
            _ = doc.remove(node);
        }
        self.by_node.remove(&node);
        if let Some(h) = handle {
            self.by_node.remove(&h);
        }
        if self.by_id.get(&id) == Some(&s) {
            self.by_id.remove(&id);
        }
        for &c in &children {
            self.forget(doc, c, false);
        }
        self.keep(children);
        self.free.push(s);
    }

    /// The next widget's id in the container being built: from `label`, or its count of its kind without one.
    fn make_id(&mut self, kind: Kind, label: Option<&str>) -> u64 {
        let o = self.stack.last_mut().expect("a container is open");
        let key = match (self.pending_id.take(), label) {
            (Some(id), _) => id,
            (None, Some(l)) => hash_str(id_part(l)),
            (None, None) => {
                let n = &mut o.ordinals[kind as usize];
                *n = n.wrapping_add(1);
                u64::from(*n) | 1 << 40
            }
        };
        mix(mix(o.seed, kind as u64), key)
    }

    /// Puts the widget with `id` next in the container being built: last frame's, moved if it has to be, or a
    /// new one.
    fn place(&mut self, doc: &mut Document, kind: Kind, mut id: u64, at: &'static Location<'static>) -> u32 {
        let top = self.stack.len() - 1;
        let parent = self.stack[top].slot;
        let mut tries = 0u64;
        let found = loop {
            match self.by_id.get(&id).copied() {
                Some(s) if self.slots[s as usize].parent == parent && self.slots[s as usize].kind == kind => {
                    if self.slots[s as usize].seen != self.frame {
                        break Some(s);
                    }
                    if tries == 0 {
                        self.problems.push(Problem {
                            message: format!(
                                "two {} widgets with the same id in one container: give one a `##` suffix, \
                                 `Ui::id` or a `Ui::scope`",
                                kind_name(kind)
                            ),
                            location: at,
                        });
                    }
                    tries += 1;
                    id = mix(id, tries);
                }
                _ => break None,
            }
        };
        let body = self.slots[parent as usize].body.expect("a container has a body");
        let o = &mut self.stack[top];
        let before = match o.last {
            Some(l) => doc.tree().node(l).next_sibling(),
            None => doc.tree().node(body).first_child(),
        };
        let s = match found {
            Some(s) => {
                let j = self.slots[s as usize].index as usize;
                if j >= o.cursor {
                    // Last frame's widgets before it are passed: removed at the end, or moved here if they come.
                    o.cursor = j + 1;
                } else {
                    let node = self.slots[s as usize].node;
                    doc.move_node(node, body, before)
                        .expect("sprig-im's elements stay in the page");
                }
                s
            }
            None => {
                let (template, paths) = self.templates[kind as usize].expect("a widget kind has a template");
                let node = doc
                    .insert_template(body, before, &template)
                    .expect("sprig-im's elements stay in the page");
                let part = |p: Option<&[u8]>| p.map(|p| child_at(doc, node, p));
                let slot = Slot {
                    id,
                    kind,
                    node,
                    label: part(paths.label),
                    body: part(paths.body),
                    value: part(paths.value),
                    fill: part(paths.fill),
                    rail: part(paths.rail),
                    handle: part(paths.handle),
                    parent,
                    index: u32::MAX,
                    seen: 0,
                    children: Kids::Empty,
                    classes: NO_CLASSES,
                    shown: f32::NAN,
                    shown_hash: 0,
                    held: false,
                    input: Input::default(),
                };
                let s = match self.free.pop() {
                    Some(s) => {
                        self.slots[s as usize] = slot;
                        s
                    }
                    None => {
                        self.slots.push(slot);
                        (self.slots.len() - 1) as u32
                    }
                };
                self.by_id.insert(id, s);
                self.by_node.insert(node, (s, WHOLE));
                if let Some(h) = self.slots[s as usize].handle {
                    self.by_node.insert(h, (s, HANDLE));
                }
                s
            }
        };
        let slot = &mut self.slots[s as usize];
        slot.seen = self.frame;
        let o = &mut self.stack[top];
        o.last = Some(slot.node);
        // A container past the room in place takes memory let go of before making its own.
        if let Kids::In(n, items) = &o.next
            && usize::from(*n) == items.len()
            && let Some(mut v) = self.pool.pop()
        {
            v.extend_from_slice(items);
            o.next = Kids::Many(v);
        }
        o.next.push(s);
        // The page's classes from `Ui::class`, changed only when they change.
        let (node, old) = (slot.node, slot.classes);
        if self.class_sets.text(old) != self.pending_classes {
            let new = self.class_sets.take(&self.pending_classes);
            for c in self.class_sets.text(old).split_whitespace() {
                doc.set_class(node, c, false);
            }
            for c in self.class_sets.text(new).split_whitespace() {
                doc.set_class(node, c, true);
            }
            self.class_sets.release(old);
            self.slots[s as usize].classes = new;
        }
        self.pending_classes.clear();
        s
    }
}

/// The widgets in a container, in order: most hold a few, kept in place.
type Kids = Packed<u32, 6>;

/// A slot with no classes of the page's own.
const NO_CLASSES: u32 = u32::MAX;

/// The class strings slots have from [`Ui::class`], one copy of each however many widgets have it, counted so that
/// one no widget has any more is let go of (a page may make them up as it goes, one per row).
#[derive(Default)]
struct ClassSets {
    by_text: FastMap<Arc<str>, u32>,
    /// By entry: its text (`None` once let go of) and how many slots have it.
    entries: Vec<(Option<Arc<str>>, u32)>,
    /// Entries let go of, to use again.
    free: Vec<u32>,
}

impl ClassSets {
    /// Entry `e`'s text.
    fn text(&self, e: u32) -> &str {
        self.entries
            .get(e as usize)
            .and_then(|(t, _)| t.as_deref())
            .unwrap_or("")
    }

    /// One slot more has `text`: its entry ([`NO_CLASSES`] for none), made if no slot has it yet.
    fn take(&mut self, text: &str) -> u32 {
        if text.is_empty() {
            return NO_CLASSES;
        }
        let e = match self.by_text.get(text) {
            Some(&e) => e,
            None => {
                let shared: Arc<str> = text.into();
                let e = match self.free.pop() {
                    Some(e) => {
                        self.entries[e as usize].0 = Some(shared.clone());
                        e
                    }
                    None => {
                        self.entries.push((Some(shared.clone()), 0));
                        (self.entries.len() - 1) as u32
                    }
                };
                self.by_text.insert(shared, e);
                e
            }
        };
        self.entries[e as usize].1 += 1;
        e
    }

    /// One slot fewer has entry `e`: let go of when none has.
    fn release(&mut self, e: u32) {
        let Some((text, count)) = self.entries.get_mut(e as usize) else {
            return;
        };
        *count -= 1;
        if *count == 0
            && let Some(t) = text.take()
        {
            self.by_text.remove(&*t);
            self.free.push(e);
        }
    }
}

fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Root => "root",
        Kind::Text => "text",
        Kind::Button => "button",
        Kind::Check => "checkbox",
        Kind::Radio => "radio",
        Kind::Slider => "slider",
        Kind::Progress => "progress",
        Kind::Input => "input",
        Kind::Separator => "separator",
        Kind::Space => "space",
        Kind::Row => "row",
        Kind::Grid => "grid",
        Kind::Group => "group",
        Kind::Window => "window",
        Kind::Collapse => "collapsing",
        Kind::Tree => "tree node",
        Kind::Plot => "plot",
        Kind::Html => "html",
    }
}

/// Where element `node` is drawn: [`Document::element_rect`], moved by the translates on it and its
/// ancestors (a window's).
fn drawn_rect(doc: &Document, node: NodeId) -> Option<sprig_document::Rect> {
    let mut rect = doc.element_rect(node)?;
    let mut at = Some(node);
    while let Some(n) = at {
        if let Some((dx, dy)) = doc.translate(n) {
            rect.x += dx;
            rect.y += dy;
        }
        at = doc.tree().node(n).parent();
    }
    Some(rect)
}

/// The node at `path`, child indices down from `node`.
fn child_at(doc: &Document, node: NodeId, path: &[u8]) -> NodeId {
    let tree = doc.tree();
    path.iter().fold(node, |n, &i| {
        tree.children(n).nth(usize::from(i)).expect("a template has its parts")
    })
}

fn mix(a: u64, b: u64) -> u64 {
    let mut h = FastHasher::default();
    h.write_u64(a);
    h.write_u64(b);
    h.finish()
}

fn hash_str(s: &str) -> u64 {
    let mut h = FastHasher::default();
    h.write(s.as_bytes());
    h.write_u8(0xff);
    h.finish()
}

/// What of a label its id is made from: all of it, or what follows `###`.
fn id_part(label: &str) -> &str {
    label.find("###").map_or(label, |i| &label[i + 3..])
}

/// What of a label is shown: what's before `##`.
fn shown_part(label: &str) -> &str {
    label.find("##").map_or(label, |i| &label[..i])
}

/// Builds one frame of a [`Context`]'s UI: each call is a widget, put after the last.
pub struct Ui<'a> {
    cx: &'a mut Context,
    doc: &'a mut Document,
}

impl Ui<'_> {
    /// The page, for what the widgets don't do.
    pub fn document(&mut self) -> &mut Document {
        self.doc
    }

    /// Puts classes of the page's own (separated by spaces) on the next widget, as well as its `im-` one.
    pub fn class(&mut self, classes: &str) -> &mut Self {
        if !self.cx.pending_classes.is_empty() {
            self.cx.pending_classes.push(' ');
        }
        self.cx.pending_classes.push_str(classes);
        self
    }

    /// Sets the next widget's id, instead of its label or its count.
    pub fn id(&mut self, key: impl std::hash::Hash) -> &mut Self {
        let mut h = FastHasher::default();
        key.hash(&mut h);
        self.cx.pending_id = Some(h.finish());
        self
    }

    /// Makes the next collapsing section or tree node open the first time it's built.
    pub fn default_open(&mut self) -> &mut Self {
        self.cx.pending_open = true;
        self
    }

    /// Builds widgets with ids made from `key` too, and counted from the start: give each item of a list its
    /// own scope.
    pub fn scope<R>(&mut self, key: impl std::hash::Hash, build: impl FnOnce(&mut Self) -> R) -> R {
        let mut h = FastHasher::default();
        key.hash(&mut h);
        let o = self.cx.stack.last_mut().expect("a container is open");
        let (seed, ordinals) = (o.seed, o.ordinals);
        o.seed = mix(seed, h.finish());
        o.ordinals = [0; KINDS];
        let r = build(self);
        let o = self.cx.stack.last_mut().expect("a container is open");
        o.seed = seed;
        o.ordinals = ordinals;
        r
    }

    #[track_caller]
    fn widget(&mut self, kind: Kind, label: Option<&str>) -> u32 {
        let id = self.cx.make_id(kind, label);
        self.cx.place(self.doc, kind, id, Location::caller())
    }

    fn slot(&self, s: u32) -> &Slot {
        &self.cx.slots[s as usize]
    }

    fn set_label(&mut self, s: u32, text: &str) {
        if let Some(n) = self.slot(s).label {
            self.doc.set_text(n, text);
        }
    }

    /// Sets a text node of widget `s` to `text` written out.
    fn set_shown(&mut self, node: Option<NodeId>, text: impl Display) {
        let Some(n) = node else { return };
        let mut buf = std::mem::take(&mut self.cx.scratch);
        buf.clear();
        _ = write!(buf, "{text}");
        self.doc.set_text(n, &buf);
        self.cx.scratch = buf;
    }

    /// Sets `transform: translateX(x%)` on `node`.
    fn set_shift(&mut self, node: Option<NodeId>, percent: f32) {
        let Some(n) = node else { return };
        let mut buf = std::mem::take(&mut self.cx.scratch);
        buf.clear();
        _ = write!(buf, "transform: translateX({percent}%)");
        self.doc.set_attr(n, "style", Some(&buf));
        self.cx.scratch = buf;
    }

    fn response(&self, s: u32, clicked: bool, changed: bool) -> Response {
        let slot = self.slot(s);
        let hovered = self
            .doc
            .tree()
            .get(slot.node)
            .is_some_and(|n| n.state.contains(ElementState::HOVER));
        Response {
            node: slot.node,
            clicked,
            changed,
            hovered,
            held: slot.held,
            submitted: slot.input.submitted,
        }
    }

    /// Shows `on` as widget `s`'s `class`, changing it only when it changes.
    fn show_flag(&mut self, s: u32, class: &str, on: bool) {
        let shown = if on { 1.0 } else { 0.0 };
        let slot = &mut self.cx.slots[s as usize];
        if slot.shown != shown {
            slot.shown = shown;
            let node = slot.node;
            self.doc.set_class(node, class, on);
        }
    }

    /// Builds the widgets in container `s` with `build`.
    fn inside<R>(&mut self, s: u32, build: impl FnOnce(&mut Self) -> R) -> R {
        self.cx.open(s);
        let r = build(self);
        self.cx.close(self.doc);
        r
    }

    /// A line of text: `ui.text("hello")`, or `ui.text(format_args!("{fps} fps"))` without allocating.
    #[track_caller]
    pub fn text(&mut self, text: impl Display) -> Response {
        let s = self.widget(Kind::Text, None);
        self.set_shown(self.slot(s).label, text);
        self.response(s, false, false)
    }

    /// A button: [`Response::clicked`] when it's activated.
    #[track_caller]
    pub fn button(&mut self, label: &str) -> Response {
        let s = self.widget(Kind::Button, Some(label));
        self.set_label(s, shown_part(label));
        let clicked = self.slot(s).input.clicks > 0;
        self.response(s, clicked, false)
    }

    /// A checkbox for `value`, which a click turns over.
    #[track_caller]
    pub fn checkbox(&mut self, label: &str, value: &mut bool) -> Response {
        let s = self.widget(Kind::Check, Some(label));
        self.set_label(s, shown_part(label));
        let flips = self.slot(s).input.clicks;
        if flips % 2 == 1 {
            *value = !*value;
        }
        self.show_flag(s, "on", *value);
        self.response(s, flips > 0, flips % 2 == 1)
    }

    /// A radio button that sets `current` to `value`, shown on while they're equal.
    #[track_caller]
    pub fn radio<T: PartialEq>(&mut self, label: &str, current: &mut T, value: T) -> Response {
        let s = self.widget(Kind::Radio, Some(label));
        self.set_label(s, shown_part(label));
        let clicked = self.slot(s).input.clicks > 0;
        let changed = clicked && *current != value;
        let on = changed || *current == value;
        if changed {
            *current = value;
        }
        self.show_flag(s, "on", on);
        self.response(s, clicked, changed)
    }

    /// A slider for `value` in `range`: pressing or dragging on its track sets it.
    #[track_caller]
    pub fn slider(&mut self, label: &str, value: &mut f32, range: RangeInclusive<f32>) -> Response {
        let s = self.widget(Kind::Slider, Some(label));
        self.set_label(s, shown_part(label));
        let (lo, hi) = (*range.start(), *range.end());
        let span = hi - lo;
        let slot = self.slot(s);
        let mut changed = false;
        if let Some((x, _)) = slot.input.drag.or(slot.input.press)
            && let Some(track) = slot.handle.and_then(|t| drawn_rect(self.doc, t))
            && track.w > 0.0
        {
            let t = ((x - track.x) / track.w).clamp(0.0, 1.0);
            let v = lo + t * span;
            changed = v != *value;
            *value = v;
        }
        let t = if span > 0.0 {
            ((*value - lo) / span).clamp(0.0, 1.0)
        } else {
            0.0
        };
        if self.slot(s).shown != t {
            self.cx.slots[s as usize].shown = t;
            let (fill, rail) = (self.slot(s).fill, self.slot(s).rail);
            self.set_shift(fill, (t - 1.0) * 100.0);
            self.set_shift(rail, t * 100.0);
        }
        let v = *value;
        self.set_shown(self.slot(s).value, format_args!("{v:.2}"));
        self.response(s, false, changed)
    }

    /// A progress bar, `fraction` (0 to 1) of the way along.
    #[track_caller]
    pub fn progress(&mut self, fraction: f32) -> Response {
        let s = self.widget(Kind::Progress, None);
        let t = fraction.clamp(0.0, 1.0);
        if self.slot(s).shown != t {
            self.cx.slots[s as usize].shown = t;
            let fill = self.slot(s).fill;
            self.set_shift(fill, (t - 1.0) * 100.0);
        }
        let percent = (t * 100.0).round();
        self.set_shown(self.slot(s).value, format_args!("{percent}%"));
        self.response(s, false, false)
    }

    /// A text field for `value`: typing in it changes `value`, and changing `value` changes what it shows.
    #[track_caller]
    pub fn input_text(&mut self, label: &str, value: &mut String) -> Response {
        let s = self.widget(Kind::Input, Some(label));
        self.set_label(s, shown_part(label));
        let field = self.slot(s).body.expect("a text field");
        let edited = self.slot(s).input.edited;
        let typed = self.doc.value(field).unwrap_or("");
        let changed = edited && typed != value.as_str();
        if changed {
            value.clear();
            value.push_str(typed);
        } else if typed != value.as_str() {
            self.doc.set_value(field, value);
        }
        self.response(s, false, changed)
    }

    /// A line between widgets.
    #[track_caller]
    pub fn separator(&mut self) -> Response {
        let s = self.widget(Kind::Separator, None);
        self.response(s, false, false)
    }

    /// Empty space `height` pixels tall: what a list draws in place of the rows it leaves out.
    #[track_caller]
    pub fn space(&mut self, height: f32) -> Response {
        let s = self.widget(Kind::Space, None);
        let h = height.max(0.0);
        if self.slot(s).shown != h {
            self.cx.slots[s as usize].shown = h;
            let node = self.slot(s).node;
            let mut buf = std::mem::take(&mut self.cx.scratch);
            buf.clear();
            _ = write!(buf, "height: {h}px");
            self.doc.set_attr(node, "style", Some(&buf));
            self.cx.scratch = buf;
        }
        self.response(s, false, false)
    }

    /// Widgets side by side.
    #[track_caller]
    pub fn row<R>(&mut self, build: impl FnOnce(&mut Self) -> R) -> R {
        let s = self.widget(Kind::Row, None);
        self.inside(s, build)
    }

    /// Widgets one under another, as one item: a card in a grid, say.
    #[track_caller]
    pub fn group<R>(&mut self, build: impl FnOnce(&mut Self) -> R) -> R {
        let s = self.widget(Kind::Group, None);
        self.inside(s, build)
    }

    /// Widgets in a grid of `columns` equal columns, filled a row at a time.
    #[track_caller]
    pub fn grid<R>(&mut self, columns: u16, build: impl FnOnce(&mut Self) -> R) -> R {
        let s = self.widget(Kind::Grid, None);
        let n = f32::from(columns.max(1));
        if self.slot(s).shown != n {
            self.cx.slots[s as usize].shown = n;
            let node = self.slot(s).node;
            let mut buf = std::mem::take(&mut self.cx.scratch);
            buf.clear();
            _ = write!(buf, "grid-template-columns: repeat({n}, 1fr)");
            self.doc.set_attr(node, "style", Some(&buf));
            self.cx.scratch = buf;
        }
        self.inside(s, build)
    }

    /// A window with a title bar to drag it by, over the page; its widgets are built inside it.
    #[track_caller]
    pub fn window<R>(&mut self, title: &str, build: impl FnOnce(&mut Self) -> R) -> R {
        let s = self.widget(Kind::Window, Some(title));
        self.set_label(s, shown_part(title));
        let slot = &self.cx.slots[s as usize];
        let (id, node, input) = (slot.id, slot.node, slot.input);
        let windows = &mut self.cx.windows;
        let st = self.cx.state.entry(id).or_insert_with(|| {
            let k = *windows as f32;
            *windows += 1;
            Stored {
                pos: (20.0 + 30.0 * k, 20.0 + 30.0 * k),
                ..Stored::default()
            }
        });
        if let Some(at) = input.press {
            st.grab = Some((at, st.pos));
        }
        if let (Some((from, pos)), Some(at)) = (st.grab, input.drag) {
            st.pos = (pos.0 + at.0 - from.0, pos.1 + at.1 - from.1);
        }
        if input.released {
            st.grab = None;
        }
        let pos = st.pos;
        self.doc.set_translate(node, Some(pos));
        self.inside(s, build)
    }

    /// A section with a header that opens and closes it: `build` runs while it's open. Returns what `build` did,
    /// if it ran.
    #[track_caller]
    pub fn collapsing<R>(&mut self, label: &str, build: impl FnOnce(&mut Self) -> R) -> Option<R> {
        self.fold(Kind::Collapse, label, build)
    }

    /// A node of a tree: a [`Ui::collapsing`] section drawn as a line, its children indented under it.
    #[track_caller]
    pub fn tree_node<R>(&mut self, label: &str, build: impl FnOnce(&mut Self) -> R) -> Option<R> {
        self.fold(Kind::Tree, label, build)
    }

    #[track_caller]
    fn fold<R>(&mut self, kind: Kind, label: &str, build: impl FnOnce(&mut Self) -> R) -> Option<R> {
        let first = std::mem::take(&mut self.cx.pending_open);
        let s = self.widget(kind, Some(label));
        self.set_label(s, shown_part(label));
        let slot = self.slot(s);
        let (id, clicks) = (slot.id, slot.input.clicks);
        let st = self.cx.state.entry(id).or_insert(Stored {
            open: first,
            ..Stored::default()
        });
        if clicks % 2 == 1 {
            st.open = !st.open;
        }
        let open = st.open;
        self.show_flag(s, "open", open);
        self.inside(s, |ui| open.then(|| build(ui)))
    }

    /// A line plot of `values`, scaled to fit.
    #[track_caller]
    pub fn plot_lines(&mut self, label: &str, values: &[f32]) -> Response {
        let s = self.widget(Kind::Plot, Some(label));
        self.set_label(s, shown_part(label));
        let (lo, hi) = values.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), &v| {
            (lo.min(v), hi.max(v))
        });
        let range = if hi > lo { hi - lo } else { 1.0 };
        let mut buf = std::mem::take(&mut self.cx.scratch);
        buf.clear();
        let step = if values.len() > 1 {
            100.0 / (values.len() - 1) as f32
        } else {
            0.0
        };
        for (i, &v) in values.iter().enumerate() {
            let y = 31.0 - (v - lo) / range * 30.0;
            _ = write!(buf, "{:.1},{:.1} ", i as f32 * step, y);
        }
        let hash = hash_str(&buf);
        if self.slot(s).shown_hash != hash {
            self.cx.slots[s as usize].shown_hash = hash;
            if let Some(line) = self.slot(s).fill {
                self.doc.set_attr(line, "points", Some(buf.trim_end()));
            }
        }
        self.cx.scratch = buf;
        self.response(s, false, false)
    }

    /// Markup of the page's own, in a `div`: parsed again only when it changes.
    #[track_caller]
    pub fn html(&mut self, markup: &str) -> Response {
        let s = self.widget(Kind::Html, None);
        let hash = hash_str(markup);
        if self.slot(s).shown_hash != hash {
            self.cx.slots[s as usize].shown_hash = hash;
            let node = self.slot(s).node;
            let kids: Vec<NodeId> = self.doc.tree().children(node).collect();
            for k in kids {
                _ = self.doc.remove(k);
            }
            _ = self.doc.insert_html(node, None, markup);
        }
        self.response(s, false, false)
    }
}
