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
use std::fmt::Display;
use std::panic::Location;
use std::rc::Rc;

use sprig_bind::{Binding, Bindings};
pub use sprig_bind::{Var, bind};
use sprig_components::{self as c, Component, Kit, Made, Parts};
pub use sprig_document::{CodeSite, Document, EditError, Event, EventKind, NodeId};
use sprig_document::{EventCursor, FocusFrom, User};
pub use sprig_widgets_macros::css;
#[doc(hidden)]
pub use sprig_widgets_macros::ui as __ui;

use blocks::{Block, Place, Scope};
use popups::Popups;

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
/// - Tool widgets: `toggle("Snap", on)`, `drag("Speed", speed, DragSpec::default())`, `drag_int(..)`,
///   `vec2`/`vec3`/`vec4("Position", pos, spec)`, `combo("Mode", mode, names)`, `search("Find", text)`,
///   `color("Tint", tint)`, `color3(..)`, `list_box("Layer", layer, names)`, `list_box_multi("Tags", tags, names)`,
///   `tabs(names, current)`, `tool("Move", mode.get() == 0) => mode.set(0)`, `tool_separator()`,
///   `menu_item("Open", "Ctrl+O") => open()`, `menu_check("Grid", "", grid)`, and the containers `app()`,
///   `menu_bar()`, `menu("File")`, `toolbar()`, `panel("Title")`, `props()`, `prop("Name")`,
///   `prop_group("Name", open)` and `status_bar()`.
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

mod basic;
mod blocks;
mod color;
mod dock;
mod dock_side;
mod frame;
mod lists;
mod log;
mod menus;
mod popups;
mod spin;
#[cfg(test)]
mod spin_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_dock;
#[cfg(test)]
mod tests_dock_hide;
#[cfg(test)]
mod tests_lists;
#[cfg(test)]
mod tests_menus;
#[cfg(test)]
mod tests_places;
#[cfg(test)]
mod tests_tools;
mod tools;
mod tree;

pub use dock::DockHooks;
pub use lists::TableVars;
pub use sprig_components::dock::{CloseScope, Dock, DockLayout, DropZone, PanelOptions, Side, TabAction};
pub use sprig_components::{Column, DragSpec, Level, Sort, SpinSpec, TreeMove, TreeRow, icons, tree_key};
pub use tree::TreeView;

/// What a handler did with an event: [`Reply::Handled`] stops it going further up the tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reply {
    Handled,
    Unhandled,
}

type Handler = Box<dyn FnMut(&mut Document, &Event) -> Reply>;
/// Run at each update, after the events and the bindings they set off, while the part of the tree that made it
/// lasts.
pub(crate) type Tick = Box<dyn FnMut(&mut Document)>;
pub(crate) type Build = Box<dyn FnMut(&mut Ui, &mut Document, NodeId)>;
pub(crate) type BuildRow<T> = dyn FnMut(&mut Ui, &mut Document, NodeId, Var<T>);
/// Where a drag began, and where what it moves was then.
pub(crate) type Grab = Option<((f32, f32), (f32, f32))>;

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
    ticks: Vec<(u32, Tick)>,
    popups: Popups,
    shared: Rc<Shared>,
    /// The icon the next tool or tree item gets ([`Ui::icon`]).
    icon: Option<String>,
    /// While a widget builds parts of its own, where its method was called ([`Ui::parts_at`]).
    outer: Option<&'static Location<'static>>,
}

/// What handlers ask the UI to do once the events are handled.
#[derive(Default)]
pub(crate) struct Shared {
    /// What to focus at the start of the next update, once the page has drawn it, and whether to select its text.
    focus: Cell<Option<(User, NodeId, FocusFrom, bool)>>,
    /// An item or a choice was clicked: every open popup closes, and the focus goes back where it came from.
    closing: Cell<Option<User>>,
    menu_focus: RefCell<Vec<(User, sprig_components::menu::Focus)>>,
    /// What the user pressed this update, for what closes on a press outside it.
    pressed: RefCell<Vec<NodeId>>,
}

impl Shared {
    pub(crate) fn menu_focus(&self, user: User, focus: sprig_components::menu::Focus) {
        self.menu_focus.borrow_mut().push((user, focus));
    }

    /// Focuses `node` at the start of the next update, and selects its text when `select`.
    pub(crate) fn focus_next(&self, user: User, node: NodeId, from: FocusFrom, select: bool) {
        self.focus.set(Some((user, node, from, select)));
    }

    /// Closes every open popup once the events are handled.
    pub(crate) fn close_popups(&self, user: User) {
        self.closing.set(Some(user));
    }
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
            ticks: Vec::new(),
            popups: Popups::default(),
            shared: Rc::default(),
            icon: None,
            outer: None,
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
        // A field shown last update can take the focus now that it's drawn.
        if let Some((user, node, from, select)) = self.shared.focus.take()
            && doc.focus(user, Some(node), from)
            && select
        {
            doc.select_all(user);
        }
        // Each event is read once, however many times this runs before the next update.
        self.events.extend_from_slice(self.cursor.read(doc));
        let events = std::mem::take(&mut self.events);
        for e in &events {
            if matches!(
                e.kind,
                EventKind::Press { .. } | EventKind::ContextMenu { .. } | EventKind::Focused
            ) {
                self.popups.navigation.cancel(e.user);
            }
        }
        self.popups.navigation.begin(doc);
        {
            let mut pressed = self.shared.pressed.borrow_mut();
            pressed.clear();
            pressed.extend(
                events
                    .iter()
                    .filter(|e| matches!(e.kind, EventKind::Press { .. }))
                    .map(|e| e.node),
            );
        }
        self.binds.take_events(doc, &events);
        let mut activated = self.popups.before(doc, &events);
        for e in &events {
            if e.kind == EventKind::Activated
                && let Some(i) = activated
                    .iter()
                    .position(|&(user, node, _)| user == e.user && node == e.node)
            {
                if let Some(node) = activated.remove(i).2 {
                    self.dispatch(doc, &Event { node, ..e.clone() });
                }
                continue;
            }
            self.dispatch(doc, e);
        }
        self.events = events;
        self.events.clear();
        self.popups.after(doc, &self.shared);
        for (user, focus) in self.shared.menu_focus.borrow_mut().drain(..) {
            self.popups.navigation.defer(user, focus);
        }
        // Ticks see what the events wrote, and what they write is shown this update too.
        let ran = self.flush(doc);
        if self.ticks.is_empty() {
            return ran;
        }
        for (_, tick) in &mut self.ticks {
            tick(doc);
        }
        ran + self.flush(doc)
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

    /// Runs `tick` at each update, after the events and the bindings they set off, while the part of the tree being
    /// built lasts: for what follows the page rather than a value (the pointer resting, a list's scroll).
    pub(crate) fn tick(&mut self, tick: impl FnMut(&mut Document) + 'static) {
        let scope = self.place().scope;
        self.ticks.push((scope, Box::new(tick)));
        self.scope_mut().extras = true;
    }

    /// Runs `done` when the part of the tree being built goes.
    pub(crate) fn on_drop(&mut self, done: impl FnOnce() + 'static) {
        self.scope_mut().drops.push(Box::new(done));
    }

    /// Where the code building the next widget is: the app's call of its method, or of the widget whose parts
    /// are being built ([`Ui::parts_at`]).
    #[track_caller]
    fn site(&mut self) -> CodeSite {
        // Not `map_or_else(CodeSite::caller, ..)`: called through a function value, it would name the closure's
        // caller in `core`.
        match self.outer {
            Some(at) => at.into(),
            None => CodeSite::caller(),
        }
    }

    /// Builds a widget's own parts with `build`, later, from closures kept for it: each says it was built at
    /// `at`, where the widget's method was called (the outermost such widget's, when they nest).
    pub(crate) fn parts_at<R>(&mut self, at: &'static Location<'static>, build: impl FnOnce(&mut Self) -> R) -> R {
        let outer = self.outer;
        self.outer = Some(outer.unwrap_or(at));
        let r = build(self);
        self.outer = outer;
        r
    }

    /// Runs the app's own `build` inside a widget's [`Ui::parts_at`]: its widgets say where they were called.
    pub(crate) fn app_code<R>(&mut self, build: impl FnOnce(&mut Self) -> R) -> R {
        let outer = self.outer.take();
        let r = build(self);
        self.outer = outer;
        r
    }

    /// Puts a copy of `component` into `parent`.
    ///
    /// # Panics
    ///
    /// If `parent` isn't an element of the page.
    #[track_caller]
    pub fn component(&mut self, doc: &mut Document, parent: NodeId, component: &Component) -> Made {
        let before = self.before(parent);
        let made = self
            .kit
            .insert(doc, parent, before, component)
            .expect("a widget's parent is an element of the page");
        doc.set_site(made.node, self.site());
        self.made(parent, made.node);
        made
    }

    /// Puts an element of markup `markup` into `parent` (one element, parsed once however often it's put) and
    /// returns it: for what the components don't cover, as [`ui!`]'s plain elements are.
    ///
    /// # Panics
    ///
    /// If `markup` isn't one element, or `parent` isn't an element of the page.
    #[track_caller]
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
    #[track_caller]
    pub fn static_text(&mut self, doc: &mut Document, parent: NodeId, text: &str) -> NodeId {
        let before = self.before(parent);
        let node = doc
            .create_text(parent, before, text)
            .expect("a widget's parent is an element of the page");
        doc.set_site(node, self.site());
        self.made(parent, node);
        node
    }

    /// Puts markup of the page's own into `parent`, in an element with the class `sp-html`, and returns that.
    #[track_caller]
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
    #[track_caller]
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
    #[track_caller]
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
    #[track_caller]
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
    #[track_caller]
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
    #[track_caller]
    pub fn effect(&mut self, doc: &mut Document, effect: impl FnMut(&mut Document) + 'static) -> Binding {
        let b = self.binds.effect(doc, effect);
        self.keep(b);
        b
    }
}
