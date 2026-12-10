//! Immediate mode for Sprig: build the UI from Rust code every frame, as with Dear ImGui, and get a styled HTML
//! page out of it.
//!
//! ```
//! use sprig_document::{Document, Viewport};
//! use sprig_im::Context;
//!
//! // No markup needed: the UI is the whole page.
//! let mut doc = Document::new();
//! let mut im = Context::new(&mut doc);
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
//! Every widget is one of [`sprig_components`]' components, a plain element with an `sp-` class (`sp-button`,
//! `sp-window`, `sp-slider`...), styled by their default theme ([`THEME`]), which the page restyles with CSS: one
//! more class or an id outranks it (`#ui .sp-button`), and the colors are custom properties on the container
//! (`--sp-accent` and the rest). The same markup written by hand or by another builder looks the same.
//! [`Ui::class`] puts classes of the page's own on the next widget.

use std::fmt::{Display, Write as _};
use std::hash::Hasher as _;
use std::panic::Location;

use sprig_components::{Component, Parts};
use sprig_document::{
    AnimationEvent, Document, EditError, ElementState, Event, EventCursor, EventKind, NodeId, Template, Translate,
};
use sprig_hash::{FastHasher, FastMap, Packed};

mod basic;
mod classes;
#[cfg(test)]
mod tests;

use classes::ClassSets;

/// The default theme: dark, with rounded corners and quick hover transitions. [`Context::mount`] adds it to the
/// page as the style sheet named [`sprig_components::THEME_NAME`]; replace it with [`Document::set_stylesheet`]
/// under that name.
pub use sprig_components::THEME;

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

/// Each kind's component: its markup and where its parts are.
fn component_of(kind: Kind) -> Option<&'static Component> {
    use sprig_components as c;
    Some(match kind {
        Kind::Root => return None,
        Kind::Text => &c::TEXT,
        Kind::Button => &c::BUTTON,
        Kind::Check => &c::CHECKBOX,
        Kind::Radio => &c::RADIO,
        Kind::Slider => &c::SLIDER,
        Kind::Progress => &c::PROGRESS,
        Kind::Input => &c::FIELD,
        Kind::Separator => &c::SEPARATOR,
        Kind::Space => &c::SPACE,
        Kind::Row => &c::ROW,
        Kind::Grid => &c::GRID,
        Kind::Group => &c::GROUP,
        Kind::Window => &c::WINDOW,
        Kind::Collapse => &c::COLLAPSE,
        Kind::Tree => &c::TREE,
        Kind::Plot => &c::PLOT,
        Kind::Html => &c::HTML,
    })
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
    /// [`Document::drawn_rect`].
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
    templates: Vec<Option<(Template, Parts)>>,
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
    /// Where the context got to in the document's events.
    cursor: EventCursor,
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
    pending_at: Option<(f32, f32)>,
}

impl Context {
    /// An immediate-mode UI that is the whole page: mounted on `doc`'s `<body>` (made if there isn't one), which
    /// the theme then fills the view with, in its colors. Made for a [`Document::new`], with no markup at all:
    ///
    /// ```
    /// use sprig_document::Document;
    /// use sprig_im::Context;
    ///
    /// let mut doc = Document::new();
    /// let mut im = Context::new(&mut doc);
    /// im.frame(&mut doc, |ui| {
    ///     ui.window("Hello", |ui| ui.text("Nothing to set up."));
    /// });
    /// ```
    pub fn new(doc: &mut Document) -> Context {
        let body = sprig_components::body(doc);
        Context::mount(doc, body).expect("the body is an element, and the built-in components parse")
    }

    /// Mounts an immediate-mode UI on element `root`: its children are the context's from now on (any it has
    /// are removed). Adds [`THEME`] to the page and turns its event log on ([`Document::set_event_log`]): the
    /// context reads each frame's [`Document::events`], as any other front end on the page does too.
    pub fn mount(doc: &mut Document, root: NodeId) -> Result<Context, EditError> {
        if doc.tree().element(root).is_none() {
            return Err(EditError::Stale);
        }
        let kids: Vec<NodeId> = doc.tree().children(root).collect();
        for k in kids {
            doc.remove(k)?;
        }
        doc.set_class(root, sprig_components::ROOT_CLASS, true);
        doc.set_stylesheet(sprig_components::THEME_NAME, THEME);
        doc.set_event_log(true);
        let mut templates = Vec::with_capacity(KINDS);
        for kind in ALL {
            templates.push(match component_of(kind) {
                Some(c) => Some((doc.template(c.markup)?, c.parts)),
                None => None,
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
            cursor: EventCursor::default(),
            touched: Vec::new(),
            state: FastMap::default(),
            windows: 0,
            problems: Vec::new(),
            scratch: String::new(),
            class_sets: ClassSets::default(),
            pending_classes: String::new(),
            pending_id: None,
            pending_open: false,
            pending_at: None,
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
    /// [`Document::animation_events`]), which the context reads at the start of each frame, since it keeps the
    /// document's event log on.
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
        // Each event is read once, however many frames run before the next update.
        if self.cursor.new_frame(doc) {
            self.animations.extend_from_slice(doc.animation_events());
        }
        self.events.extend_from_slice(self.cursor.read(doc));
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
        self.pending_at = None;
        s
    }
}

/// The widgets in a container, in order: most hold a few, kept in place.
type Kids = Packed<u32, 6>;

/// A slot with no classes of the page's own.
const NO_CLASSES: u32 = u32::MAX;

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

    /// Puts classes of the page's own (separated by spaces) on the next widget, as well as its `sp-` one.
    pub fn class(&mut self, classes: &str) -> &mut Self {
        if !self.cx.pending_classes.is_empty() {
            self.cx.pending_classes.push(' ');
        }
        self.cx.pending_classes.push_str(classes);
        self
    }

    /// Where the next window starts out, from its container's top-left (the page's, for a [`Context::new`]):
    /// used when it's first shown, and dragging moves it from there. Without it, windows start in a cascade.
    pub fn at(&mut self, x: f32, y: f32) -> &mut Self {
        self.cx.pending_at = Some((x, y));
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

    /// Moves `node` right by `percent` of its width, painted alone: no style text, nothing restyled. (A fill
    /// starts a whole width left, in the theme.)
    fn set_shift(&mut self, node: Option<NodeId>, percent: f32) {
        let Some(n) = node else { return };
        self.doc.set_offset(n, Some(Translate::percent(percent, 0.0)));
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
}
