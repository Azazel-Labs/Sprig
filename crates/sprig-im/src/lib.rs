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

use sprig_components::{Parts, TreeRow};
use sprig_document::{
    AnimationEvent, Document, EditError, ElementState, Event, EventCursor, EventKind, FocusFrom, Key, Modifiers,
    NodeId, Template, Translate, User,
};
use sprig_hash::{FastHasher, FastMap, Packed};

mod basic;
mod classes;
mod fields;
mod kinds;
mod layout;
mod log;
mod menus;
mod props;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_tools;
mod tree;

use classes::ClassSets;
pub use fields::SEARCH_FROM;
use kinds::{KINDS, Kind, component_of, kind_name};
pub use log::Level;
pub use props::Inspect;
pub use sprig_components::{DragSpec, Flavor, set_flavor};

/// The default theme: dark, with rounded corners and quick hover transitions. [`Context::mount`] adds it to the
/// page as the style sheet named [`sprig_components::THEME_NAME`]; replace it with [`Document::set_stylesheet`]
/// under that name.
pub use sprig_components::THEME;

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
    /// The deepest element a press went down on, on any of its parts: a tree row's arrow, say.
    pressed: Option<NodeId>,
    /// Where a secondary press asked for a context menu.
    context: Option<(f32, f32)>,
    /// The focus came to it.
    focused: bool,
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
    icon: Option<NodeId>,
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
    /// Where it is in its tree view, as the keys see it (a tree item's).
    row: TreeRow,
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
    /// The id of what in it is open or chosen: a menu bar's open menu.
    pick: u64,
    /// A drag field's value when its drag went down, whether the drag has moved past [`DRAG_THRESHOLD`], and
    /// whether (and since which frame) it's being typed in.
    ///
    /// [`DRAG_THRESHOLD`]: sprig_components::DRAG_THRESHOLD
    value: f64,
    moved: bool,
    editing: bool,
    since: u64,
}

/// A split being built: its slot, its first pane's once built, which way it splits and the first pane's share.
#[derive(Clone, Copy, Debug)]
struct SplitAt {
    slot: u32,
    first: Option<u32>,
    vertical: bool,
    fraction: f32,
}

/// A navigation key that went down this frame, and the widget it went to (the one the focus was in).
#[derive(Clone, Copy, Debug)]
struct KeyPress {
    slot: Option<u32>,
    key: Key,
    user: User,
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
    /// Each kind's template, parsed the first time a widget of the kind is built.
    templates: [Option<(Template, Parts)>; KINDS],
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
    /// Where each press this frame went down: what a popup checks to close when one lands outside it.
    presses: Vec<NodeId>,
    /// The navigation keys that went down this frame, in order.
    keys: Vec<KeyPress>,
    /// Escape went down this frame: open popups close.
    escape: bool,
    /// The user whose input came last: the one a widget moves the focus of.
    user: User,
    /// What to focus at the start of the next frame, once the page has drawn it (an element just shown can't
    /// take the focus until then), and whether to select its text.
    focus_next: Option<(User, NodeId, FocusFrom, bool)>,
    /// A menu's item or a picker's option was chosen: the popups it's in close as they end.
    closing: bool,
    /// How many popups (menus, pickers, context menus) are being built inside one another.
    popups: u32,
    /// How deep the tree item being built is in its tree view.
    tree_depth: u16,
    /// The id of a tree item the keys moved to last frame: it reports a click, so the selection follows.
    pending_select: Option<u64>,
    /// The text typed into each picker's search box, by its id.
    filters: FastMap<u64, String>,
    /// The next widget's icon, from [`Ui::icon`].
    pending_icon: String,
    /// The menu bars and menus being built, innermost last, by id, and whether each is a bar: whose open menu a
    /// menu is.
    menu_owners: Vec<(u64, bool)>,
    /// The splits being built, innermost last.
    splits: Vec<SplitAt>,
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
            icon: None,
            parent: ROOT,
            index: 0,
            seen: 0,
            children: Kids::Empty,
            classes: NO_CLASSES,
            shown: f32::NAN,
            shown_hash: 0,
            held: false,
            row: TreeRow::default(),
            input: Input::default(),
        };
        Ok(Context {
            templates: [None; KINDS],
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
            presses: Vec::new(),
            keys: Vec::new(),
            escape: false,
            user: User::FIRST,
            focus_next: None,
            closing: false,
            popups: 0,
            tree_depth: 0,
            pending_select: None,
            filters: FastMap::default(),
            pending_icon: String::new(),
            menu_owners: Vec::new(),
            splits: Vec::new(),
        })
    }

    /// Builds a frame of the UI: `build` calls a widget for each that's shown, in order, and the page is changed
    /// to match. Input passed to the document since the last frame is what the widgets' [`Response`]s report.
    /// Update the document after.
    pub fn frame<R>(&mut self, doc: &mut Document, build: impl FnOnce(&mut Ui<'_>) -> R) -> R {
        self.frame += 1;
        self.problems.clear();
        self.take_input(doc);
        if let Some((user, node, from, select)) = self.focus_next.take()
            && doc.focus(user, Some(node), from)
            && select
        {
            doc.select_all(user);
        }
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
        self.presses.clear();
        self.keys.clear();
        self.escape = false;
        // Each event is read once, however many frames run before the next update.
        if self.cursor.new_frame(doc) {
            self.animations.extend_from_slice(doc.animation_events());
        }
        self.events.extend_from_slice(self.cursor.read(doc));
        for e in self.events.drain(..) {
            match e.kind {
                EventKind::Press { .. } | EventKind::ContextMenu { .. } => {
                    self.presses.push(e.node);
                    self.user = e.user;
                }
                EventKind::Key { key, .. } => {
                    self.escape |= key == Key::Escape;
                    self.user = e.user;
                }
                EventKind::Activated => self.user = e.user,
                _ => {}
            }
            let mut at = Some(e.node);
            let found = loop {
                let Some(n) = at else { break None };
                if let Some(&hit) = self.by_node.get(&n) {
                    break Some(hit);
                }
                at = doc.tree().get(n).and_then(|n| n.parent());
            };
            if let EventKind::Key { key, .. } = e.kind {
                self.keys.push(KeyPress {
                    slot: found.map(|(s, _)| s),
                    key,
                    user: e.user,
                });
                continue;
            }
            let Some((s, part)) = found else { continue };
            let slot = &mut self.slots[s as usize];
            let i = &mut slot.input;
            match e.kind {
                EventKind::Activated => i.clicks += 1,
                EventKind::Edited => i.edited = true,
                EventKind::Submitted => i.submitted = true,
                EventKind::Focused => i.focused = true,
                EventKind::ContextMenu { x, y } => i.context = Some((x, y)),
                EventKind::Press { x, y } if part == HANDLE => {
                    slot.held = true;
                    i.press = Some((x, y));
                    i.pressed = Some(e.node);
                }
                EventKind::Press { .. } => i.pressed = Some(e.node),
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
                let (template, paths) = match self.templates[kind as usize] {
                    Some(t) => t,
                    None => {
                        let c = component_of(kind).expect("a widget kind has a template");
                        let t = (doc.template(c.markup).expect("the built-in components parse"), c.parts);
                        self.templates[kind as usize] = Some(t);
                        t
                    }
                };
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
                    icon: part(paths.icon),
                    parent,
                    index: u32::MAX,
                    seen: 0,
                    children: Kids::Empty,
                    classes: NO_CLASSES,
                    shown: f32::NAN,
                    shown_hash: 0,
                    held: false,
                    row: TreeRow::default(),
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
        // The icon from `Ui::icon`, shown with the class `with-icon`.
        if let Some(icon) = self.slots[s as usize].icon {
            let node = self.slots[s as usize].node;
            doc.set_class(node, "with-icon", !self.pending_icon.is_empty());
            if let Some(text) = doc.tree().node(icon).first_child() {
                doc.set_text(text, &self.pending_icon);
            }
        }
        self.pending_icon.clear();
        s
    }
}

/// The widgets in a container, in order: most hold a few, kept in place.
type Kids = Packed<u32, 6>;

/// A slot with no classes of the page's own.
const NO_CLASSES: u32 = u32::MAX;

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

    /// Sets widget `s`'s label to `text`: one left empty (`"##id"`) is hidden, with the class `nolabel`, so the
    /// control takes the row.
    fn set_label(&mut self, s: u32, text: &str) {
        let slot = self.slot(s);
        let (node, label) = (slot.node, slot.label);
        if let Some(n) = label {
            self.doc.set_text(n, text);
            self.doc.set_class(node, "nolabel", text.is_empty());
        }
    }

    /// The state kept for widget `s`'s id.
    fn stored(&mut self, s: u32) -> &mut Stored {
        let id = self.cx.slots[s as usize].id;
        self.cx.state.entry(id).or_default()
    }

    /// Focuses `node` at the start of the next frame, once the page has drawn it, and selects its text when
    /// `select`.
    fn focus_next(&mut self, node: NodeId, from: FocusFrom, select: bool) {
        self.cx.focus_next = Some((self.cx.user, node, from, select));
    }

    /// Whether a press this frame went down outside element `node` (and what's in it).
    fn pressed_outside(&self, node: NodeId) -> bool {
        self.cx.presses.iter().any(|&p| !self.contains(node, p))
    }

    /// Whether `node` is `ancestor` or inside it.
    fn contains(&self, ancestor: NodeId, node: NodeId) -> bool {
        let tree = self.doc.tree();
        let mut at = Some(node);
        while let Some(n) = at {
            if n == ancestor {
                return true;
            }
            at = tree.get(n).and_then(|n| n.parent());
        }
        false
    }

    /// Whether element `node` is under a pointer.
    fn hovered(&self, node: NodeId) -> bool {
        self.doc
            .tree()
            .get(node)
            .is_some_and(|n| n.state.contains(ElementState::HOVER))
    }

    /// Places popup `popup` (a `position: fixed` box) with its top-left at `(x, y)` on the page, moved left or
    /// up to stay in view; `flip` is how far up it goes instead when it doesn't fit below (an anchor's height).
    fn place_popup(&mut self, popup: NodeId, (x, y): (f32, f32), flip: f32) {
        let drawn = self.doc.drawn_rect(popup);
        let size = drawn.map_or((0.0, 0.0), |r| (r.w, r.h));
        // A transformed ancestor (a window, a menu's popup) holds a fixed box as the page would: its translate is
        // from where the box lands without it.
        let origin = match (drawn, self.doc.translate(popup)) {
            (Some(r), Some((tx, ty))) => (r.x - tx, r.y - ty),
            (Some(r), None) => (r.x, r.y),
            _ => self.transformed_origin(popup),
        };
        let view = self.doc.current().map_or((f32::INFINITY, f32::INFINITY), |f| {
            (f.viewport.width, f.viewport.height)
        });
        let x = x.min(view.0 - size.0).max(0.0);
        let y = if y + size.1 > view.1 && y - flip - size.1 >= 0.0 {
            y - flip - size.1
        } else {
            y.min(view.1 - size.1).max(0.0)
        };
        self.doc
            .set_translate(popup, Some(((x - origin.0).round(), (y - origin.1).round())));
    }

    /// Where a fixed box with no offsets lands, before it's drawn: at its nearest translated ancestor, or the
    /// page's corner.
    fn transformed_origin(&self, node: NodeId) -> (f32, f32) {
        let tree = self.doc.tree();
        let mut at = tree.get(node).and_then(|n| n.parent());
        while let Some(n) = at {
            if self.doc.translate(n).is_some() {
                return self.doc.drawn_rect(n).map_or((0.0, 0.0), |r| (r.x, r.y));
            }
            at = tree.get(n).and_then(|n| n.parent());
        }
        (0.0, 0.0)
    }

    /// The modifier keys the last user to give input holds: Ctrl or Shift on a click that adds to a selection.
    pub fn modifiers(&self) -> Modifiers {
        self.doc.modifiers(self.cx.user)
    }

    /// Gives the next widget an icon (a tool's, a tree item's): a short text, a glyph of the page's icon font.
    pub fn icon(&mut self, icon: &str) -> &mut Self {
        self.cx.pending_icon.clear();
        self.cx.pending_icon.push_str(icon);
        self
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
