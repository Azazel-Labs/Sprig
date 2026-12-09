//! Sprig's retained widgets: a tree of buttons, checkboxes, sliders, windows and lists built once, whose text,
//! state and structure follow values in Rust ([`Var`]s), and whose events bubble up the tree to handlers until one
//! says it handled them.
//!
//! The widgets are [`sprig_components`]' components, so they look like immediate mode's and like markup written by
//! hand with the same classes, styled by the same theme. What they show is kept by [`sprig_bind`]'s bindings: a
//! frame where nothing was written runs nothing, and a write changes only what read it.
//!
//! ```
//! use sprig_document::Document;
//! use sprig_widgets::Ui;
//!
//! // No markup needed: the UI is the whole page.
//! let mut doc = Document::new();
//! let mut ui = Ui::new(&mut doc);
//! let app = ui.root();
//!
//! let volume = ui.var(0.5f32);
//! let muted = ui.var(false);
//! let settings = ui.window(&mut doc, app, "Settings");
//! ui.slider(&mut doc, settings, "Volume", &volume, 0.0..=1.0);
//! ui.checkbox(&mut doc, settings, "Muted", &muted);
//! let v = volume.clone();
//! ui.text(&mut doc, settings, move || format!("{:.0}%", v.get() * 100.0));
//! let v = volume.clone();
//! ui.button(&mut doc, settings, "Reset", move |_| v.set(0.5));
//!
//! // Each frame, before the page's update: handles what the user did, then shows what changed.
//! ui.update(&mut doc);
//! ```
//!
//! The [`ui!`] macro writes the same tree as markup-like Rust, cloning the values each closure reads into it.
//!
//! # Structure
//!
//! [`Ui::show_if`] builds a part of the tree while a condition holds, and [`Ui::each`] builds a row for each item
//! of a list, keyed so that a reordered list moves its rows and keeps their state. What a part built (its
//! elements, bindings, handlers and parts of its own) goes when it does. Their content is put where they were
//! built, before an element of their own with the `hidden` attribute that marks the place.
//!
//! # Events
//!
//! [`Ui::on`] puts a handler on an element. An event goes to the element it happened to, then to each element up
//! from it to the element the UI is mounted on, and each handler there in the order they were put, until one
//! returns [`Reply::Handled`]. A button's click, a checkbox's toggle and a slider's drag are handlers like any
//! other, so a handler on an element around them sees what they didn't handle.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::fmt::{Display, Write as _};
use std::hash::Hash;
use std::ops::RangeInclusive;
use std::rc::Rc;

use sprig_bind::{Binding, Bindings};
pub use sprig_bind::{Var, bind};
use sprig_components::{self as c, Component, Kit, Made, Parts};
use sprig_document::EventCursor;
pub use sprig_document::{Document, EditError, Event, EventKind, NodeId};
pub use sprig_widgets_macros::css;
#[doc(hidden)]
pub use sprig_widgets_macros::ui as __ui;

/// Builds a tree of widgets from markup-like Rust: `ui! { ui, doc, parent; [values] items }`.
///
/// `ui` is a `&mut Ui`, `doc` a `&mut Document` and `parent` the element to build into. `[values]` names the
/// [`Var`]s (or anything else cheap to clone) that closures read: each closure the macro writes gets clones of
/// those it uses. The items:
///
/// - Widgets, as [`Ui`]'s methods without the page and the parent, always written as calls:
///   `button("Save") => saved.set(true)`, `checkbox("Muted", muted)`, `slider("Volume", volume, 0.0..=1.0)`,
///   `field("Name", name)`, `progress(done.get())`, `radio("Easy", level, Level::Easy)`, `plot("Frame", times)`,
///   `label("Plain")`, `html("<b>markup</b>")`, `separator()`, `space()`. `text("{} points", score.get())` is
///   text that follows what it formats. Containers hold items in braces: `row() { .. }`, `group() { .. }`,
///   `grid() { .. }`, `window("Title") { .. }`, `collapse("More", open) { .. }`, `tree("Node", open) { .. }`.
/// - Plain elements: `div.card(id = "hp", title = name.get(), class:low = health.get() < 20) { .. }`. Classes
///   after dots and attributes given as string literals are written into the element's markup; other attributes
///   follow their expressions, and `class:name = on` keeps a class while `on` is true. `=> handler` after one
///   runs on activation. A tag that's also a widget's name (`button`, `label`, `progress`) is the element when
///   a class follows it: `button.line { .. }` is a plain `<button>`, `button("Go")` the widget.
/// - Text: a string literal is a text node.
/// - `if cond { .. }`: built while `cond` is true ([`Ui::show_if`]).
/// - `for item in items by key { .. }`: a row per item of a `Var<Vec<T>>`, keyed by `key` computed from `item` as
///   a `&T`; in the row, `item` is the row's `Var<T>` ([`Ui::each`]).
/// - `name @ item` names what an item made (its element, or a container's body) for the items after it.
///
/// A handler (after `=>`) is an expression run on activation, or a closure given the page: `=> |doc| ..`.
/// Mistakes it can see are compile errors at the place: a widget or element there isn't (with the nearest name),
/// the wrong number of arguments, children given to what holds none, and `on...` attributes.
///
/// ```
/// use sprig_document::Document;
/// use sprig_widgets::{Ui, ui};
///
/// let mut doc = Document::from_html("app.html", "<body><div id=app></div></body>");
/// let app = doc.element_by_id("app").unwrap();
/// let mut ui = Ui::mount(&mut doc, app).unwrap();
/// let volume = ui.var(0.5f32);
/// let muted = ui.var(false);
/// let names = ui.var(vec!["Ada".to_owned(), "Bo".to_owned()]);
///
/// ui! { &mut ui, &mut doc, app; [volume, muted, names]
///     window("Settings") {
///         slider("Volume", volume, 0.0..=1.0)
///         checkbox("Muted", muted)
///         text("{:.0}%", volume.get() * 100.0)
///         if !muted.get() {
///             p.hint { "Sound is on" }
///         }
///         for name in names by name.clone() {
///             text("Hi {}", name.get())
///         }
///         button("Reset") => volume.set(0.5)
///     }
/// }
/// ui.update(&mut doc);
/// ```
///
/// Mistakes caught at compile time, each pointing at what's wrong:
///
/// ```compile_fail
/// # use sprig_widgets::{Ui, ui};
/// # fn f(ui: &mut Ui, doc: &mut sprig_document::Document, root: sprig_document::NodeId) {
/// ui! { ui, doc, root; [] buton("Save") } // no widget or element `buton`: did you mean `button`?
/// # }
/// ```
///
/// ```compile_fail
/// # use sprig_widgets::{Ui, ui};
/// # fn f(ui: &mut Ui, doc: &mut sprig_document::Document, root: sprig_document::NodeId) {
/// ui! { ui, doc, root; [] checkbox("Muted") } // `checkbox` takes (label, value), given 1
/// # }
/// ```
///
/// ```compile_fail
/// # use sprig_widgets::{Ui, ui};
/// # fn f(ui: &mut Ui, doc: &mut sprig_document::Document, root: sprig_document::NodeId) {
/// ui! { ui, doc, root; [] separator } // `separator` is a widget, written as a call: `separator()`
/// # }
/// ```
///
/// ```compile_fail
/// # use sprig_widgets::{Ui, ui};
/// # fn f(ui: &mut Ui, doc: &mut sprig_document::Document, root: sprig_document::NodeId) {
/// ui! { ui, doc, root; [] input(type = "text") { "words" } } // `<input>` holds nothing
/// # }
/// ```
///
/// ```compile_fail
/// # use sprig_widgets::{Ui, ui};
/// # fn f(ui: &mut Ui, doc: &mut sprig_document::Document, root: sprig_document::NodeId) {
/// ui! { ui, doc, root; [] div(onclick = "go()") } // `onclick` isn't run: handle activation with `=> handler`
/// # }
/// ```
#[macro_export]
macro_rules! ui {
    ($($tokens:tt)*) => {
        $crate::__ui! { $crate; $($tokens)* }
    };
}

#[cfg(test)]
mod tests;

/// What a handler did with an event: [`Reply::Handled`] stops it going further up the tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reply {
    Handled,
    Unhandled,
}

type Handler = Box<dyn FnMut(&mut Document, &Event) -> Reply>;
type Build = Box<dyn FnMut(&mut Ui, &mut Document, NodeId)>;
type BuildRow<T> = dyn FnMut(&mut Ui, &mut Document, NodeId, Var<T>);
/// Where a drag began, and where what it moves was then.
type Grab = Option<((f32, f32), (f32, f32))>;

/// What a part of the tree made, to take away with it.
#[derive(Default)]
struct Scope {
    bindings: Vec<Binding>,
    /// Elements it put handlers on.
    handled: Vec<NodeId>,
    blocks: Vec<u32>,
    /// What it put straight into its block's parent: the elements to remove with it, and to move with its row.
    tops: Vec<NodeId>,
}

/// A part being built: what it makes is its scope's, and what it puts into `parent` goes before `anchor`.
#[derive(Clone, Copy)]
struct Place {
    scope: u32,
    parent: NodeId,
    anchor: Option<NodeId>,
}

/// A part of the tree that follows a value: shown while a condition holds, or a row per item of a list.
struct Block {
    parent: NodeId,
    /// The hidden element its content goes before.
    anchor: NodeId,
    /// The binding that queues it when what it follows changes.
    watch: Binding,
    kind: BlockKind,
}

enum BlockKind {
    If {
        shown: Rc<Cell<bool>>,
        build: Build,
        content: Option<u32>,
    },
    Each(Box<dyn Rows>),
}

/// A keyed list's rows, whatever its items' type.
trait Rows {
    /// Brings the rows in step with the items: rows kept by key, new ones built, gone ones removed, and all in
    /// the items' order before `anchor`.
    fn sync(&mut self, ui: &mut Ui, doc: &mut Document, parent: NodeId, anchor: NodeId);
    /// The rows' scopes, to remove with the list.
    fn scopes(&self) -> Vec<u32>;
}

struct Each<T, K> {
    items: Var<Vec<T>>,
    key: Box<dyn Fn(&T) -> K>,
    row: Rc<RefCell<BuildRow<T>>>,
    rows: Vec<Row<T, K>>,
}

struct Row<T, K> {
    key: K,
    item: Var<T>,
    scope: u32,
}

impl<T: Clone + PartialEq + 'static, K: Eq + Hash + 'static> Rows for Each<T, K> {
    fn sync(&mut self, ui: &mut Ui, doc: &mut Document, parent: NodeId, anchor: NodeId) {
        let items = self.items.peek();
        let mut old: HashMap<K, (Var<T>, u32)> = HashMap::with_capacity(self.rows.len());
        let mut dupes = Vec::new();
        for Row { key, item, scope } in self.rows.drain(..) {
            // Two rows with one key: the first is kept by it, the rest go.
            match old.entry(key) {
                Entry::Occupied(_) => dupes.push(scope),
                Entry::Vacant(v) => {
                    v.insert((item, scope));
                }
            }
        }
        let mut rows = Vec::with_capacity(items.len());
        for item in items {
            let key = (self.key)(&item);
            let row = match old.remove(&key) {
                Some((var, scope)) => {
                    var.set(item);
                    Row { key, item: var, scope }
                }
                None => {
                    let var = ui.binds.var(item);
                    let row = self.row.clone();
                    let v = var.clone();
                    let scope = ui.build_in(doc, parent, Some(anchor), move |ui, doc| {
                        (row.borrow_mut())(ui, doc, parent, v)
                    });
                    Row { key, item: var, scope }
                }
            };
            rows.push(row);
        }
        for s in dupes.into_iter().chain(old.into_values().map(|(_, s)| s)) {
            ui.drop_scope(doc, s);
        }
        // In order: from the last row up, each moved only when what follows it isn't what should.
        let mut next = anchor;
        for r in rows.iter().rev() {
            let Some(scope) = ui.scopes[r.scope as usize].as_ref() else {
                continue;
            };
            for &top in scope.tops.iter().rev() {
                if doc.tree().get(top).and_then(|n| n.next_sibling()) != Some(next) {
                    _ = doc.move_node(top, parent, Some(next));
                }
                next = top;
            }
        }
        self.rows = rows;
    }

    fn scopes(&self) -> Vec<u32> {
        self.rows.iter().map(|r| r.scope).collect()
    }
}

/// A tree of widgets mounted on an element of a page. Build it with its methods (or [`ui!`]), and call
/// [`Ui::update`] once a frame, before the page's update.
pub struct Ui {
    binds: Bindings,
    kit: Kit,
    root: NodeId,
    handlers: HashMap<NodeId, Vec<(u32, Handler)>>,
    scopes: Vec<Option<Scope>>,
    free_scopes: Vec<u32>,
    blocks: Vec<Option<Block>>,
    free_blocks: Vec<u32>,
    /// Blocks whose value changed, to bring in step after the bindings run.
    dirty: Rc<RefCell<Vec<u32>>>,
    settling: bool,
    building: Vec<Place>,
    events: Vec<Event>,
    /// Where the toolkit got to in the document's events.
    cursor: EventCursor,
    windows: u32,
}

impl std::fmt::Debug for Ui {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Ui")
            .field("root", &self.root)
            .field("bindings", &self.binds.len())
            .field("handled", &self.handlers.len())
            .finish_non_exhaustive()
    }
}

/// The scope of what's built straight into the UI, never taken away.
const ROOT_SCOPE: u32 = 0;

impl Ui {
    /// A tree of widgets that is the whole page: mounted on `doc`'s `<body>` (made if there isn't one), which the
    /// theme then fills the view with, in its colors. Made for a [`Document::new`], with no markup at all; build
    /// into [`Ui::root`]. Styles of the app's own go in with [`Document::set_stylesheet`].
    pub fn new(doc: &mut Document) -> Ui {
        let body = sprig_components::body(doc);
        Ui::mount(doc, body).expect("the body is an element, and the built-in components parse")
    }

    /// Mounts a tree of widgets on element `root`, adding [`sprig_components::THEME`] to the page and turning its
    /// event log on ([`Document::set_event_log`]): [`Ui::update`] reads each frame's [`Document::events`], as any
    /// other front end on the page does too.
    pub fn mount(doc: &mut Document, root: NodeId) -> Result<Ui, EditError> {
        let kit = Kit::new(doc, root)?;
        doc.set_event_log(true);
        Ok(Ui {
            binds: Bindings::new(),
            kit,
            root,
            handlers: HashMap::new(),
            scopes: vec![Some(Scope::default())],
            free_scopes: Vec::new(),
            blocks: Vec::new(),
            free_blocks: Vec::new(),
            dirty: Rc::default(),
            settling: false,
            building: Vec::new(),
            events: Vec::new(),
            cursor: EventCursor::default(),
            windows: 0,
        })
    }

    /// The element the UI is mounted on.
    pub fn root(&self) -> NodeId {
        self.root
    }

    /// A new value for widgets to follow.
    pub fn var<T>(&self, value: T) -> Var<T> {
        self.binds.var(value)
    }

    /// Handles the user's input since the last call, then brings everything that follows a value written since
    /// in step with it. Returns how many bindings ran: none in a frame where nothing was written.
    pub fn update(&mut self, doc: &mut Document) -> usize {
        // Each event is read once, however many times this runs before the next update.
        self.events.extend_from_slice(self.cursor.read(doc));
        let events = std::mem::take(&mut self.events);
        self.binds.take_events(doc, &events);
        for e in &events {
            self.dispatch(doc, e);
        }
        self.events = events;
        self.events.clear();
        self.flush(doc)
    }

    /// Runs the bindings of values written since the last flush, and builds and takes away the parts of the
    /// tree that follow them, until nothing more changes: what [`Ui::update`] does after the input. Returns how
    /// many bindings ran.
    pub fn flush(&mut self, doc: &mut Document) -> usize {
        let mut ran = 0;
        for _ in 0..8 {
            ran += self.binds.flush(doc);
            if self.dirty.borrow().is_empty() {
                break;
            }
            self.settle(doc);
        }
        ran
    }

    /// Sends `event` up the tree from its element, as [`Ui::update`] does with the page's events. Returns
    /// whether a handler handled it.
    pub fn dispatch(&mut self, doc: &mut Document, event: &Event) -> bool {
        let mut at = Some(event.node);
        while let Some(n) = at {
            if let Some(handlers) = self.handlers.get_mut(&n) {
                for (_, h) in handlers.iter_mut() {
                    if h(doc, event) == Reply::Handled {
                        return true;
                    }
                }
            }
            if n == self.root {
                break;
            }
            at = doc.tree().get(n).and_then(|n| n.parent());
        }
        false
    }

    // Plumbing.

    fn place(&self) -> Place {
        self.building.last().copied().unwrap_or(Place {
            scope: ROOT_SCOPE,
            parent: self.root,
            anchor: None,
        })
    }

    fn scope_mut(&mut self) -> &mut Scope {
        let s = self.place().scope;
        self.scopes[s as usize]
            .as_mut()
            .expect("the scope being built is alive")
    }

    /// Where something put into `parent` goes: before the anchor of the part being built there.
    fn before(&self, parent: NodeId) -> Option<NodeId> {
        let p = self.place();
        if p.parent == parent { p.anchor } else { None }
    }

    /// Notes `node`, just put into `parent`, as the part being built's.
    fn made(&mut self, parent: NodeId, node: NodeId) {
        let p = self.place();
        if p.parent == parent && p.anchor.is_some() {
            self.scope_mut().tops.push(node);
        }
    }

    fn keep(&mut self, binding: Binding) {
        self.scope_mut().bindings.push(binding);
    }

    /// Puts a copy of `component` into `parent`.
    ///
    /// # Panics
    ///
    /// If `parent` isn't an element of the page.
    pub fn component(&mut self, doc: &mut Document, parent: NodeId, component: &Component) -> Made {
        let before = self.before(parent);
        let made = self
            .kit
            .insert(doc, parent, before, component)
            .expect("a widget's parent is an element of the page");
        self.made(parent, made.node);
        made
    }

    /// Puts an element of markup `markup` into `parent` (one element, parsed once however often it's put) and
    /// returns it: for what the components don't cover, as [`ui!`]'s plain elements are.
    ///
    /// # Panics
    ///
    /// If `markup` isn't one element, or `parent` isn't an element of the page.
    pub fn element(&mut self, doc: &mut Document, parent: NodeId, markup: &'static str) -> NodeId {
        let component = Component {
            name: "element",
            markup,
            parts: Parts {
                body: Some(&[]),
                ..Parts::default()
            },
        };
        self.component(doc, parent, &component).node
    }

    /// Puts a text node of `text` into `parent`.
    pub fn static_text(&mut self, doc: &mut Document, parent: NodeId, text: &str) -> NodeId {
        let before = self.before(parent);
        let node = doc
            .create_text(parent, before, text)
            .expect("a widget's parent is an element of the page");
        self.made(parent, node);
        node
    }

    /// Puts markup of the page's own into `parent`, in an element with the class `sp-html`, and returns that.
    pub fn html(&mut self, doc: &mut Document, parent: NodeId, markup: &str) -> NodeId {
        let made = self.component(doc, parent, &c::HTML);
        _ = doc.insert_html(made.node, None, markup);
        made.node
    }

    /// Puts `handler` on element `node`, for the events that come to it or up to it.
    pub fn on(&mut self, node: NodeId, handler: impl FnMut(&mut Document, &Event) -> Reply + 'static) {
        let scope = self.place().scope;
        self.handlers.entry(node).or_default().push((scope, Box::new(handler)));
        self.scope_mut().handled.push(node);
    }

    /// Runs `click` when element `node` is activated (clicked, or a key or a gamepad pressed it), and stops the
    /// activation there.
    pub fn on_click(&mut self, node: NodeId, mut click: impl FnMut(&mut Document) + 'static) {
        self.on(node, move |doc, e| {
            if e.kind == EventKind::Activated && e.node == node {
                click(doc);
                Reply::Handled
            } else {
                Reply::Unhandled
            }
        });
    }

    /// Keeps `node`'s text what `text` shows: see [`Bindings::text`].
    pub fn bind_text<D: Display>(
        &mut self,
        doc: &mut Document,
        node: NodeId,
        text: impl FnMut() -> D + 'static,
    ) -> Binding {
        let b = self.binds.text(doc, node, text);
        self.keep(b);
        b
    }

    /// Keeps `node`'s text what `write` writes: see [`Bindings::text_with`].
    pub fn bind_text_with(
        &mut self,
        doc: &mut Document,
        node: NodeId,
        write: impl FnMut(&mut String) + 'static,
    ) -> Binding {
        let b = self.binds.text_with(doc, node, write);
        self.keep(b);
        b
    }

    /// Keeps class `class` on `node` while `on` is true.
    pub fn bind_class(
        &mut self,
        doc: &mut Document,
        node: NodeId,
        class: &str,
        on: impl FnMut() -> bool + 'static,
    ) -> Binding {
        let b = self.binds.class(doc, node, class, on);
        self.keep(b);
        b
    }

    /// Keeps attribute `name` on `node` what `value` shows, and off while it's `None`.
    pub fn bind_attr<D: Display>(
        &mut self,
        doc: &mut Document,
        node: NodeId,
        name: &str,
        value: impl FnMut() -> Option<D> + 'static,
    ) -> Binding {
        let b = self.binds.attr(doc, node, name, value);
        self.keep(b);
        b
    }

    /// Runs `effect` now and whenever a value it read changes, while the part of the tree being built lasts.
    pub fn effect(&mut self, doc: &mut Document, effect: impl FnMut(&mut Document) + 'static) -> Binding {
        let b = self.binds.effect(doc, effect);
        self.keep(b);
        b
    }

    // Widgets.

    /// A paragraph showing what `text` returns, kept in step with the values it reads.
    pub fn text<D: Display>(
        &mut self,
        doc: &mut Document,
        parent: NodeId,
        text: impl FnMut() -> D + 'static,
    ) -> NodeId {
        let made = self.component(doc, parent, &c::TEXT);
        self.bind_text(doc, made.node, text);
        made.node
    }

    /// A paragraph showing what `write` writes into the text it's given (empty, and kept between runs).
    pub fn text_with(
        &mut self,
        doc: &mut Document,
        parent: NodeId,
        write: impl FnMut(&mut String) + 'static,
    ) -> NodeId {
        let made = self.component(doc, parent, &c::TEXT);
        self.bind_text_with(doc, made.node, write);
        made.node
    }

    /// A paragraph of `text` that doesn't change.
    pub fn label(&mut self, doc: &mut Document, parent: NodeId, text: &str) -> NodeId {
        let made = self.component(doc, parent, &c::TEXT);
        set_label(doc, &made, text);
        made.node
    }

    /// A button that runs `click` when it's activated.
    pub fn button(
        &mut self,
        doc: &mut Document,
        parent: NodeId,
        label: &str,
        click: impl FnMut(&mut Document) + 'static,
    ) -> NodeId {
        let made = self.component(doc, parent, &c::BUTTON);
        set_label(doc, &made, label);
        self.on_click(made.node, click);
        made.node
    }

    /// A checkbox showing `value`, which a click flips.
    pub fn checkbox(&mut self, doc: &mut Document, parent: NodeId, label: &str, value: &Var<bool>) -> NodeId {
        let made = self.component(doc, parent, &c::CHECKBOX);
        set_label(doc, &made, label);
        let v = value.clone();
        self.bind_class(doc, made.node, "on", move || v.get());
        let v = value.clone();
        self.on_click(made.node, move |_| v.update(|on| *on = !*on));
        made.node
    }

    /// A radio button, chosen while `value` is `this`; a click makes it so.
    pub fn radio<T: Clone + PartialEq + 'static>(
        &mut self,
        doc: &mut Document,
        parent: NodeId,
        label: &str,
        value: &Var<T>,
        this: T,
    ) -> NodeId {
        let made = self.component(doc, parent, &c::RADIO);
        set_label(doc, &made, label);
        let (v, t) = (value.clone(), this.clone());
        self.bind_class(doc, made.node, "on", move || v.with(|v| *v == t));
        let v = value.clone();
        self.on_click(made.node, move |_| v.set(this.clone()));
        made.node
    }

    /// A slider showing `value` in `range`, which a press or a drag on its track sets.
    pub fn slider(
        &mut self,
        doc: &mut Document,
        parent: NodeId,
        label: &str,
        value: &Var<f32>,
        range: RangeInclusive<f32>,
    ) -> NodeId {
        let made = self.component(doc, parent, &c::SLIDER);
        set_label(doc, &made, label);
        let (lo, hi) = (*range.start(), *range.end());
        let span = hi - lo;
        let (fill, rail, shown) = (made.fill, made.rail, made.value);
        let v = value.clone();
        let mut buf = String::new();
        self.effect(doc, move |doc| {
            let value = v.get();
            let t = if span > 0.0 {
                ((value - lo) / span).clamp(0.0, 1.0)
            } else {
                0.0
            };
            set_shift(doc, fill, (t - 1.0) * 100.0, &mut buf);
            set_shift(doc, rail, t * 100.0, &mut buf);
            if let Some(n) = shown {
                buf.clear();
                _ = write!(buf, "{value:.2}");
                doc.set_text(n, &buf);
            }
        });
        if let Some(track) = made.handle {
            let v = value.clone();
            let held = Cell::new(false);
            self.on(track, move |doc, e| {
                let x = match e.kind {
                    EventKind::Press { x, .. } => {
                        held.set(true);
                        x
                    }
                    EventKind::Drag { x, .. } if held.get() => x,
                    EventKind::Release => {
                        held.set(false);
                        return Reply::Unhandled;
                    }
                    _ => return Reply::Unhandled,
                };
                if let Some(r) = drawn_rect(doc, track)
                    && r.w > 0.0
                {
                    v.set(lo + ((x - r.x) / r.w).clamp(0.0, 1.0) * span);
                }
                Reply::Handled
            });
        }
        made.node
    }

    /// A progress bar, what `fraction` returns (0 to 1) of the way along.
    pub fn progress(
        &mut self,
        doc: &mut Document,
        parent: NodeId,
        mut fraction: impl FnMut() -> f32 + 'static,
    ) -> NodeId {
        let made = self.component(doc, parent, &c::PROGRESS);
        let (fill, shown) = (made.fill, made.value);
        let mut buf = String::new();
        self.effect(doc, move |doc| {
            let t = fraction().clamp(0.0, 1.0);
            set_shift(doc, fill, (t - 1.0) * 100.0, &mut buf);
            if let Some(n) = shown {
                buf.clear();
                _ = write!(buf, "{:.0}%", t * 100.0);
                doc.set_text(n, &buf);
            }
        });
        made.node
    }

    /// A labeled text field bound to `value` both ways.
    pub fn field(&mut self, doc: &mut Document, parent: NodeId, label: &str, value: &Var<String>) -> NodeId {
        let made = self.component(doc, parent, &c::FIELD);
        set_label(doc, &made, label);
        let input = made.body.expect("a field has an input");
        let b = self.binds.input(doc, input, value);
        self.keep(b);
        made.node
    }

    /// A line between things.
    pub fn separator(&mut self, doc: &mut Document, parent: NodeId) -> NodeId {
        self.component(doc, parent, &c::SEPARATOR).node
    }

    /// Empty space.
    pub fn space(&mut self, doc: &mut Document, parent: NodeId) -> NodeId {
        self.component(doc, parent, &c::SPACE).node
    }

    /// A container of children side by side: returns it, to build them in.
    pub fn row(&mut self, doc: &mut Document, parent: NodeId) -> NodeId {
        self.component(doc, parent, &c::ROW).node
    }

    /// A container of children one under another: returns it, to build them in.
    pub fn group(&mut self, doc: &mut Document, parent: NodeId) -> NodeId {
        self.component(doc, parent, &c::GROUP).node
    }

    /// A container of children in a grid (set its columns with a style): returns it, to build them in.
    pub fn grid(&mut self, doc: &mut Document, parent: NodeId) -> NodeId {
        self.component(doc, parent, &c::GRID).node
    }

    /// A window titled `title`, dragged by its title bar: returns its body, to build its content in.
    pub fn window(&mut self, doc: &mut Document, parent: NodeId, title: &str) -> NodeId {
        let made = self.component(doc, parent, &c::WINDOW);
        set_label(doc, &made, title);
        let k = self.windows as f32;
        self.windows += 1;
        let pos = self.var((20.0 + 30.0 * k, 20.0 + 30.0 * k));
        let (node, p) = (made.node, pos.clone());
        self.effect(doc, move |doc| {
            doc.set_translate(node, Some(p.get()));
        });
        if let Some(bar) = made.handle {
            let grab: Cell<Grab> = Cell::new(None);
            self.on(bar, move |_, e| match e.kind {
                EventKind::Press { x, y } => {
                    grab.set(Some(((x, y), pos.peek())));
                    Reply::Handled
                }
                EventKind::Drag { x, y } => match grab.get() {
                    Some((from, at)) => {
                        pos.set((at.0 + x - from.0, at.1 + y - from.1));
                        Reply::Handled
                    }
                    None => Reply::Unhandled,
                },
                EventKind::Release => {
                    grab.set(None);
                    Reply::Unhandled
                }
                _ => Reply::Unhandled,
            });
        }
        made.body.expect("a window has a body")
    }

    /// A section with a header that opens and closes it, open while `open` is: returns its content, to build it
    /// in (it's built once, and shown while open).
    pub fn collapse(&mut self, doc: &mut Document, parent: NodeId, label: &str, open: &Var<bool>) -> NodeId {
        self.fold(doc, parent, &c::COLLAPSE, label, open)
    }

    /// A tree node: a section as [`Ui::collapse`]'s, indented.
    pub fn tree(&mut self, doc: &mut Document, parent: NodeId, label: &str, open: &Var<bool>) -> NodeId {
        self.fold(doc, parent, &c::TREE, label, open)
    }

    fn fold(
        &mut self,
        doc: &mut Document,
        parent: NodeId,
        component: &Component,
        label: &str,
        open: &Var<bool>,
    ) -> NodeId {
        let made = self.component(doc, parent, component);
        set_label(doc, &made, label);
        let o = open.clone();
        self.bind_class(doc, made.node, "open", move || o.get());
        if let Some(head) = made.handle {
            let o = open.clone();
            self.on_click(head, move |_| o.update(|open| *open = !*open));
        }
        made.body.expect("a collapsing section has content")
    }

    /// A line plot of `values`, scaled to fit.
    pub fn plot(&mut self, doc: &mut Document, parent: NodeId, label: &str, values: &Var<Vec<f32>>) -> NodeId {
        let made = self.component(doc, parent, &c::PLOT);
        set_label(doc, &made, label);
        let (line, v) = (made.fill, values.clone());
        let mut buf = String::new();
        self.effect(doc, move |doc| {
            let Some(line) = line else { return };
            buf.clear();
            v.with(|values| points(values, &mut buf));
            doc.set_attr(line, "points", Some(buf.trim_end()));
        });
        made.node
    }

    // Structure.

    /// Builds `build` into `parent` while `cond` returns true, and takes what it built away while it returns false.
    /// `build` is given the UI, the page and `parent`; it runs again each time `cond` turns true.
    pub fn show_if(
        &mut self,
        doc: &mut Document,
        parent: NodeId,
        mut cond: impl FnMut() -> bool + 'static,
        build: impl FnMut(&mut Ui, &mut Document, NodeId) + 'static,
    ) {
        let shown = Rc::new(Cell::new(false));
        let s = shown.clone();
        self.block(
            doc,
            parent,
            BlockKind::If {
                shown,
                build: Box::new(build),
                content: None,
            },
            move |queue| {
                let v = cond();
                if s.get() != v {
                    s.set(v);
                    queue();
                }
            },
        );
    }

    /// Builds a row with `row` for each item of `items` into `parent`, keyed by `key`: when the list changes, a row
    /// whose key is still there is kept (moved to its item's place, its item's value set), and the others are
    /// built or taken away. `row` is given the UI, the page, `parent` and the row's item as a value the row's
    /// widgets follow.
    pub fn each<T, K>(
        &mut self,
        doc: &mut Document,
        parent: NodeId,
        items: &Var<Vec<T>>,
        key: impl Fn(&T) -> K + 'static,
        row: impl FnMut(&mut Ui, &mut Document, NodeId, Var<T>) + 'static,
    ) where
        T: Clone + PartialEq + 'static,
        K: Eq + Hash + 'static,
    {
        let rows = Each {
            items: items.clone(),
            key: Box::new(key),
            row: Rc::new(RefCell::new(row)),
            rows: Vec::new(),
        };
        let items = items.clone();
        self.block(doc, parent, BlockKind::Each(Box::new(rows)), move |queue| {
            items.with(|_| ());
            queue();
        });
    }

    /// Makes a block in `parent`, watched by `watch` (which calls the function it's given to queue it), and
    /// brings it in step.
    fn block(
        &mut self,
        doc: &mut Document,
        parent: NodeId,
        kind: BlockKind,
        mut watch: impl FnMut(&mut dyn FnMut()) + 'static,
    ) {
        let id = match self.free_blocks.pop() {
            Some(id) => id,
            None => {
                self.blocks.push(None);
                (self.blocks.len() - 1) as u32
            }
        };
        let before = self.before(parent);
        let anchor = doc
            .create_element(parent, before, "i", &[("hidden", "")])
            .expect("a widget's parent is an element of the page");
        self.made(parent, anchor);
        let dirty = self.dirty.clone();
        let watch = self
            .binds
            .effect(doc, move |_| watch(&mut || dirty.borrow_mut().push(id)));
        self.blocks[id as usize] = Some(Block {
            parent,
            anchor,
            watch,
            kind,
        });
        self.scope_mut().blocks.push(id);
        if !self.settling {
            self.settle(doc);
        }
    }

    /// Brings the queued blocks in step.
    fn settle(&mut self, doc: &mut Document) {
        self.settling = true;
        loop {
            let Some(id) = self.dirty.borrow_mut().pop() else { break };
            let Some(mut block) = self.blocks.get_mut(id as usize).and_then(Option::take) else {
                continue;
            };
            let (parent, anchor) = (block.parent, block.anchor);
            match &mut block.kind {
                BlockKind::If { shown, build, content } => {
                    if shown.get() && content.is_none() {
                        *content = Some(self.build_in(doc, parent, Some(anchor), |ui, doc| build(ui, doc, parent)));
                    } else if !shown.get()
                        && let Some(s) = content.take()
                    {
                        self.drop_scope(doc, s);
                    }
                }
                BlockKind::Each(rows) => rows.sync(self, doc, parent, anchor),
            }
            self.blocks[id as usize] = Some(block);
        }
        self.settling = false;
    }

    /// Builds `build` in a new scope, putting what goes into `parent` before `anchor`, and returns the scope.
    fn build_in(
        &mut self,
        doc: &mut Document,
        parent: NodeId,
        anchor: Option<NodeId>,
        build: impl FnOnce(&mut Ui, &mut Document),
    ) -> u32 {
        let scope = match self.free_scopes.pop() {
            Some(s) => {
                self.scopes[s as usize] = Some(Scope::default());
                s
            }
            None => {
                self.scopes.push(Some(Scope::default()));
                (self.scopes.len() - 1) as u32
            }
        };
        self.building.push(Place { scope, parent, anchor });
        build(self, doc);
        self.building.pop();
        scope
    }

    /// Takes away what scope `s` made: its blocks' content, its bindings and handlers, and its elements.
    fn drop_scope(&mut self, doc: &mut Document, s: u32) {
        let Some(scope) = self.scopes.get_mut(s as usize).and_then(Option::take) else {
            return;
        };
        for b in scope.blocks {
            let Some(block) = self.blocks.get_mut(b as usize).and_then(Option::take) else {
                continue;
            };
            self.binds.remove(block.watch);
            match block.kind {
                BlockKind::If { content, .. } => {
                    if let Some(c) = content {
                        self.drop_scope(doc, c);
                    }
                }
                BlockKind::Each(rows) => {
                    for c in rows.scopes() {
                        self.drop_scope(doc, c);
                    }
                }
            }
            _ = doc.remove(block.anchor);
            self.free_blocks.push(b);
        }
        for b in scope.bindings {
            self.binds.remove(b);
        }
        for n in scope.handled {
            if let Some(hs) = self.handlers.get_mut(&n) {
                hs.retain(|(owner, _)| *owner != s);
                if hs.is_empty() {
                    self.handlers.remove(&n);
                }
            }
        }
        for n in scope.tops {
            _ = doc.remove(n);
        }
        self.free_scopes.push(s);
    }

    /// How many bindings are kept, handlers' elements are, and scopes are alive: to check that what's taken away
    /// leaves nothing behind.
    pub fn counts(&self) -> (usize, usize, usize) {
        (
            self.binds.len(),
            self.handlers.len(),
            self.scopes.iter().flatten().count(),
        )
    }
}

fn set_label(doc: &mut Document, made: &Made, text: &str) {
    if let Some(l) = made.label {
        doc.set_text(l, text);
    }
}

/// Sets `transform: translateX(percent%)` on `node`.
fn set_shift(doc: &mut Document, node: Option<NodeId>, percent: f32, buf: &mut String) {
    let Some(n) = node else { return };
    buf.clear();
    _ = write!(buf, "transform: translateX({percent}%)");
    doc.set_attr(n, "style", Some(buf));
}

/// A polyline's points for `values`, scaled to fit a 100 by 32 box.
fn points(values: &[f32], buf: &mut String) {
    let (lo, hi) = values.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), &v| {
        (lo.min(v), hi.max(v))
    });
    let range = if hi > lo { hi - lo } else { 1.0 };
    let step = if values.len() > 1 {
        100.0 / (values.len() - 1) as f32
    } else {
        0.0
    };
    for (i, &v) in values.iter().enumerate() {
        let y = 31.0 - (v - lo) / range * 30.0;
        _ = write!(buf, "{:.1},{:.1} ", i as f32 * step, y);
    }
}

/// Where `node` is drawn: its box, moved by its own translate and its ancestors'.
fn drawn_rect(doc: &Document, node: NodeId) -> Option<sprig_document::Rect> {
    let mut rect = doc.element_rect(node)?;
    let mut at = Some(node);
    while let Some(n) = at {
        if let Some((dx, dy)) = doc.translate(n) {
            rect.x += dx;
            rect.y += dy;
        }
        at = doc.tree().get(n).and_then(|n| n.parent());
    }
    Some(rect)
}
