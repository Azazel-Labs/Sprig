//! Fields of tool UIs: toggles, number fields dragged to scrub them, vectors, pickers and search boxes.

use std::cell::Cell;
use std::fmt::Display;
use std::rc::Rc;

use sprig_bind::Var;
use sprig_components::{
    self as c, Component, DRAG_THRESHOLD, DragSpec, Made, SEARCH_FROM, contains_folded, place_popup,
};
use sprig_document::{Document, EventKind, FocusFrom, Key, NodeId, User};

use crate::basic::set_label;
use crate::popups::{Hover, Popup};
use crate::{Reply, Ui};

/// The class of each of a vector's fields, which colors its axis.
const AXES: [&str; 4] = ["x", "y", "z", "w"];

/// A number a drag field shows, read and written through.
type Get = Rc<dyn Fn() -> f64>;
type Set = Rc<dyn Fn(f64)>;

/// Where a drag field's press, scrub and typing got to.
struct DragState {
    /// Where a press went down, and the value then.
    grab: Cell<Option<(f32, f64)>>,
    /// The press scrubbed: the click it ends in doesn't type.
    moved: Cell<bool>,
    /// Typing: 0 not, 1 begun this update, 2 the field takes the focus, 3 the field has it.
    typing: Cell<u8>,
    user: Cell<User>,
}

impl Ui {
    /// A switch showing `value`, which a click turns over.
    #[track_caller]
    pub fn toggle(&mut self, doc: &mut Document, parent: NodeId, label: &str, value: &Var<bool>) -> NodeId {
        let made = self.component(doc, parent, &c::TOGGLE);
        set_label(doc, &made, label);
        let v = value.clone();
        self.bind_class(doc, made.node, "on", move || v.get());
        let v = value.clone();
        self.on_click(made.node, move |_| v.update(|on| *on = !*on));
        made.node
    }

    /// A number field for `value`: dragged sideways, it scrubs the value by `spec.speed` a pixel (Shift ten times
    /// as fast, Alt a tenth); clicked, or Enter on it, it's a text field to type a value in, which Enter or
    /// leaving it sets and Escape drops.
    #[track_caller]
    pub fn drag(
        &mut self,
        doc: &mut Document,
        parent: NodeId,
        label: &str,
        value: &Var<f32>,
        spec: DragSpec,
    ) -> NodeId {
        let (v, w) = (value.clone(), value.clone());
        let get: Get = Rc::new(move || f64::from(v.get()));
        let set: Set = Rc::new(move |x| w.set(x as f32));
        self.drag_field(doc, parent, label, spec, None, get, set)
    }

    /// [`Ui::drag`] for an integer: `spec`'s digits after the point are left out.
    #[track_caller]
    pub fn drag_int(
        &mut self,
        doc: &mut Document,
        parent: NodeId,
        label: &str,
        value: &Var<i32>,
        spec: DragSpec,
    ) -> NodeId {
        let (v, w) = (value.clone(), value.clone());
        let get: Get = Rc::new(move || f64::from(v.get()));
        let set: Set = Rc::new(move |x| w.set(x as i32));
        self.drag_field(doc, parent, label, spec.decimals(0), None, get, set)
    }

    /// Two number fields side by side, x and y, each a [`Ui::drag`] with its axis' color.
    #[track_caller]
    pub fn vec2(
        &mut self,
        doc: &mut Document,
        parent: NodeId,
        label: &str,
        value: &Var<[f32; 2]>,
        spec: DragSpec,
    ) -> NodeId {
        self.vector(doc, parent, label, value, spec)
    }

    /// Three number fields side by side, x, y and z.
    #[track_caller]
    pub fn vec3(
        &mut self,
        doc: &mut Document,
        parent: NodeId,
        label: &str,
        value: &Var<[f32; 3]>,
        spec: DragSpec,
    ) -> NodeId {
        self.vector(doc, parent, label, value, spec)
    }

    /// Four number fields side by side, x, y, z and w.
    #[track_caller]
    pub fn vec4(
        &mut self,
        doc: &mut Document,
        parent: NodeId,
        label: &str,
        value: &Var<[f32; 4]>,
        spec: DragSpec,
    ) -> NodeId {
        self.vector(doc, parent, label, value, spec)
    }

    #[track_caller]
    pub(crate) fn vector<const N: usize>(
        &mut self,
        doc: &mut Document,
        parent: NodeId,
        label: &str,
        value: &Var<[f32; N]>,
        spec: DragSpec,
    ) -> NodeId {
        let made = self.component(doc, parent, &c::VEC);
        set_label(doc, &made, label);
        let fields = made.body.expect("a vector has its fields");
        for i in 0..N {
            let (v, w) = (value.clone(), value.clone());
            let get: Get = Rc::new(move || f64::from(v.with(|a| a[i])));
            let set: Set = Rc::new(move |x| w.update(|a| a[i] = x as f32));
            self.drag_field(doc, fields, "", spec, Some(AXES[i.min(3)]), get, set);
        }
        made.node
    }

    #[allow(clippy::too_many_arguments)]
    #[track_caller]
    fn drag_field(
        &mut self,
        doc: &mut Document,
        parent: NodeId,
        label: &str,
        spec: DragSpec,
        axis: Option<&str>,
        get: Get,
        set: Set,
    ) -> NodeId {
        let made = self.component(doc, parent, &c::DRAG);
        set_label(doc, &made, label);
        let node = made.node;
        if let Some(axis) = axis {
            doc.set_class(node, axis, true);
        }
        let field = made.body.expect("a drag field has a text field");
        let handle = made.handle.expect("a drag field has a number to drag");
        let editing = self.var(false);
        let e = editing.clone();
        self.bind_class(doc, node, "editing", move || e.get());
        if let Some(text) = made.value {
            let g = get.clone();
            let mut buf = String::new();
            self.effect(doc, move |doc| {
                buf.clear();
                spec.write(g(), &mut buf);
                doc.set_text(text, &buf);
            });
        }
        let st = Rc::new(DragState {
            grab: Cell::new(None),
            moved: Cell::new(false),
            typing: Cell::new(0),
            user: Cell::new(User::FIRST),
        });
        // Scrubbing, and a click that didn't scrub (or Enter, or a gamepad's button) to type.
        let (s, g, w, ed, shared) = (
            st.clone(),
            get.clone(),
            set.clone(),
            editing.clone(),
            self.shared.clone(),
        );
        self.on(handle, move |doc, e| match e.kind {
            EventKind::Press { x, .. } => {
                s.grab.set(Some((x, g())));
                s.moved.set(false);
                Reply::Handled
            }
            EventKind::Drag { x, .. } => {
                let Some((x0, v0)) = s.grab.get() else {
                    return Reply::Unhandled;
                };
                let dx = x - x0;
                if s.moved.get() || dx.abs() > DRAG_THRESHOLD {
                    s.moved.set(true);
                    let m = doc.modifiers(e.user);
                    let v = spec.scrub(v0, dx, m.shift, m.alt);
                    if v != g() {
                        w(v);
                    }
                }
                Reply::Handled
            }
            EventKind::Release => {
                s.grab.set(None);
                Reply::Unhandled
            }
            EventKind::Activated if e.node == handle => {
                if !s.moved.replace(false) && !ed.peek() {
                    let mut buf = String::new();
                    spec.write(g(), &mut buf);
                    doc.set_value(field, &buf);
                    ed.set(true);
                    s.typing.set(1);
                    s.user.set(e.user);
                    shared.focus_next(e.user, field, FocusFrom::Script, true);
                }
                Reply::Handled
            }
            _ => Reply::Unhandled,
        });
        // Enter sets what was typed, Escape drops it; either goes back to the number.
        let (s, g, w, ed, shared) = (
            st.clone(),
            get.clone(),
            set.clone(),
            editing.clone(),
            self.shared.clone(),
        );
        self.on(field, move |doc, e| {
            let keep = match e.kind {
                EventKind::Submitted => true,
                EventKind::Key { key: Key::Escape, .. } => false,
                _ => return Reply::Unhandled,
            };
            if s.typing.get() == 0 {
                return Reply::Unhandled;
            }
            if keep {
                commit(doc, field, spec, &*g, &*w);
            }
            s.typing.set(0);
            ed.set(false);
            shared.focus_next(e.user, handle, FocusFrom::Keyboard, false);
            Reply::Handled
        });
        // Leaving the field sets what it holds.
        self.tick(move |doc| match st.typing.get() {
            0 => {}
            1 => st.typing.set(2),
            t => {
                let focused = doc.focused(st.user.get()) == Some(field);
                if t == 2 && focused {
                    st.typing.set(3);
                } else if !focused {
                    commit(doc, field, spec, &*get, &*set);
                    st.typing.set(0);
                    editing.set(false);
                }
            }
        });
        node
    }

    /// A picker of `items`, setting `current` to the index of the one chosen. Past [`SEARCH_FROM`] items, its
    /// popup starts with a search box that filters them. Choosing one, a press outside or Escape closes it.
    #[track_caller]
    pub fn combo<S: AsRef<str>>(
        &mut self,
        doc: &mut Document,
        parent: NodeId,
        label: &str,
        current: &Var<usize>,
        items: &[S],
    ) -> NodeId {
        let names: Rc<[String]> = items.iter().map(|s| s.as_ref().to_owned()).collect();
        let (c1, c2) = (current.clone(), current.clone());
        self.combo_items(
            doc,
            parent,
            label,
            names,
            Rc::new(move || c1.get()),
            Rc::new(move |i| c2.set(i)),
        )
    }

    /// A picker of an enum's values (or any values compared by `==`), each with its name in `options`.
    #[track_caller]
    pub fn combo_enum<T: Clone + PartialEq + 'static>(
        &mut self,
        doc: &mut Document,
        parent: NodeId,
        label: &str,
        value: &Var<T>,
        options: &'static [(T, &'static str)],
    ) -> NodeId {
        let names: Rc<[String]> = options.iter().map(|(_, n)| (*n).to_owned()).collect();
        let (v, w) = (value.clone(), value.clone());
        let chosen = move || v.with(|v| options.iter().position(|(o, _)| o == v).unwrap_or(usize::MAX));
        let choose = move |i: usize| {
            if let Some((o, _)) = options.get(i) {
                w.set(o.clone());
            }
        };
        self.combo_items(doc, parent, label, names, Rc::new(chosen), Rc::new(choose))
    }

    #[allow(clippy::too_many_arguments)]
    #[track_caller]
    fn combo_items(
        &mut self,
        doc: &mut Document,
        parent: NodeId,
        label: &str,
        names: Rc<[String]>,
        chosen: Rc<dyn Fn() -> usize>,
        choose: Rc<dyn Fn(usize)>,
    ) -> NodeId {
        let n = names.clone();
        let ch = chosen.clone();
        let (made, open) = self.popup_inner(doc, parent, &c::COMBO, label, move || {
            n.get(ch()).map_or("", |s| s.as_str()).to_owned()
        });
        let (node, popup) = (made.node, made.body.expect("a picker has a popup"));
        let filter = self.var(String::new());
        if names.len() >= SEARCH_FROM {
            let search = self.component(doc, popup, &c::SEARCH);
            let input = search.body.expect("a search box has a text field");
            doc.set_attr(input, "placeholder", Some("Search"));
            let b = self.binds.input(doc, input, &filter);
            self.keep(b);
            // Typing goes to the search box as the popup opens, and the search starts over each time.
            let (o, f, shared) = (open.clone(), filter.clone(), self.shared.clone());
            let mut was = open.peek();
            self.effect(doc, move |_| {
                let now = o.get();
                if now && !was {
                    shared.focus_next(User::FIRST, input, FocusFrom::Script, false);
                } else if !now && was {
                    f.set(String::new());
                }
                was = now;
            });
        }
        for (i, name) in names.iter().enumerate() {
            let ch = chosen.clone();
            let choose = choose.clone();
            let item = self.option(doc, popup, name, move || ch() == i, move |_| choose(i));
            let (f, name) = (filter.clone(), name.clone());
            self.bind_attr(doc, item, "hidden", move || {
                f.with(|f| (!f.is_empty() && !contains_folded(&name, f)).then_some(""))
            });
        }
        node
    }

    /// A picker showing what `preview` returns, which a click opens: returns its popup, to build its choices in
    /// (with [`Ui::option`]). Choosing one, a press outside or Escape closes it.
    #[track_caller]
    pub fn combo_with<D: Display>(
        &mut self,
        doc: &mut Document,
        parent: NodeId,
        label: &str,
        mut preview: impl FnMut() -> D + 'static,
    ) -> NodeId {
        let (made, _) = self.popup_inner(doc, parent, &c::COMBO, label, move || preview().to_string());
        made.body.expect("a picker has a popup")
    }

    /// A button showing what `preview` returns, opening a popup under it (`component`'s body) when clicked: what
    /// it made, and whether it's open.
    #[track_caller]
    pub(crate) fn popup_inner(
        &mut self,
        doc: &mut Document,
        parent: NodeId,
        component: &Component,
        label: &str,
        mut preview: impl FnMut() -> String + 'static,
    ) -> (Made, Var<bool>) {
        let made = self.component(doc, parent, component);
        set_label(doc, &made, label);
        let popup = made.body.expect("a picker has a popup");
        let handle = made.handle.expect("a picker has a button");
        if let Some(v) = made.value {
            self.effect(doc, move |doc| {
                doc.set_text(v, &preview());
            });
        }
        let open = self.var(false);
        let o = open.clone();
        self.bind_class(doc, popup, "open", move || o.get());
        let o = open.clone();
        self.on_click(handle, move |_| o.update(|open| *open = !*open));
        let width = Cell::new(f32::NAN);
        self.popup(Popup {
            menu: false,
            scope: 0,
            area: made.node,
            open: open.clone(),
            group: None,
            head: Some(handle),
            hover: Hover::Off,
            back: self.var(Some(handle)),
            place: Box::new(move |doc| {
                let Some(r) = doc.drawn_rect(handle) else { return };
                place_popup(doc, popup, (r.x, r.y + r.h + 2.0), r.h + 4.0);
                let w = r.w.round();
                if width.get() != w {
                    width.set(w);
                    doc.set_attr(popup, "style", Some(&format!("min-width: {w}px")));
                }
            }),
            was: false,
        });
        (made, open)
    }

    /// A choice in a picker's popup or a list, shown chosen while `selected` returns true. Clicking it runs
    /// `click` and closes the popup it's in.
    #[track_caller]
    pub fn option(
        &mut self,
        doc: &mut Document,
        parent: NodeId,
        label: &str,
        selected: impl FnMut() -> bool + 'static,
        mut click: impl FnMut(&mut Document) + 'static,
    ) -> NodeId {
        let made = self.component(doc, parent, &c::OPTION);
        set_label(doc, &made, label);
        let node = made.node;
        self.bind_class(doc, node, "on", selected);
        let shared = self.shared.clone();
        self.on(node, move |doc, e| {
            if e.kind == EventKind::Activated && e.node == node {
                click(doc);
                shared.close_popups(e.user);
                Reply::Handled
            } else {
                Reply::Unhandled
            }
        });
        node
    }

    /// A search or filter box bound to `value` both ways, showing `hint` while it's empty.
    #[track_caller]
    pub fn search(&mut self, doc: &mut Document, parent: NodeId, hint: &str, value: &Var<String>) -> NodeId {
        let made = self.component(doc, parent, &c::SEARCH);
        let field = made.body.expect("a search box has a text field");
        doc.set_attr(field, "placeholder", Some(hint));
        self.take_hints(doc, field);
        let b = self.binds.input(doc, field, value);
        self.keep(b);
        made.node
    }
}

/// Sets a drag field's value to what its text field holds, if that's a number and a different one.
fn commit(doc: &Document, field: NodeId, spec: DragSpec, get: &dyn Fn() -> f64, set: &dyn Fn(f64)) {
    if let Some(v) = doc.value(field).and_then(|t| spec.parse(t))
        && v != get()
    {
        set(v);
    }
}
