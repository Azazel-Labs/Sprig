//! Fields of tool UIs: toggles, number fields dragged to scrub them, vectors, pickers and search boxes.

use sprig_components::{DRAG_THRESHOLD, DragSpec, SEARCH_FROM, contains_folded};
use sprig_document::{FocusFrom, Key};

use crate::{Kind, Response, Ui, mix, shown_part};

/// The class of each of a vector's fields, which colors its axis.
const AXES: [&str; 4] = ["x", "y", "z", "w"];

impl Ui<'_> {
    /// A switch for `value`, which a click turns over.
    #[track_caller]
    pub fn toggle(&mut self, label: &str, value: &mut bool) -> Response {
        let s = self.widget(Kind::Toggle, Some(label));
        self.set_label(s, shown_part(label));
        let flips = self.slot(s).input.clicks;
        if flips % 2 == 1 {
            *value = !*value;
        }
        self.show_flag(s, "on", *value);
        self.response(s, flips > 0, flips % 2 == 1)
    }

    /// A number field for `value`: dragged sideways, it scrubs the value by `spec.speed` a pixel (Shift ten times
    /// as fast, Alt a tenth); clicked, or Enter on it, it's a text field to type a value in, which Enter or
    /// leaving it sets and Escape drops.
    #[track_caller]
    pub fn drag(&mut self, label: &str, value: &mut f32, spec: DragSpec) -> Response {
        let (r, v) = self.drag_field(label, f64::from(*value), spec, None);
        if r.changed {
            *value = v as f32;
        }
        r
    }

    /// [`Ui::drag`] for an integer: `spec`'s digits after the point are left out.
    #[track_caller]
    pub fn drag_int(&mut self, label: &str, value: &mut i32, spec: DragSpec) -> Response {
        let spec = spec.decimals(0);
        let (r, v) = self.drag_field(label, f64::from(*value), spec, None);
        if r.changed {
            *value = v as i32;
        }
        r
    }

    /// Two number fields side by side, x and y, each a [`Ui::drag`] with its axis' color.
    #[track_caller]
    pub fn vec2(&mut self, label: &str, value: &mut [f32; 2], spec: DragSpec) -> Response {
        self.vector(label, value, spec)
    }

    /// Three number fields side by side, x, y and z.
    #[track_caller]
    pub fn vec3(&mut self, label: &str, value: &mut [f32; 3], spec: DragSpec) -> Response {
        self.vector(label, value, spec)
    }

    /// Four number fields side by side, x, y, z and w.
    #[track_caller]
    pub fn vec4(&mut self, label: &str, value: &mut [f32; 4], spec: DragSpec) -> Response {
        self.vector(label, value, spec)
    }

    #[track_caller]
    pub(crate) fn vector(&mut self, label: &str, value: &mut [f32], spec: DragSpec) -> Response {
        let s = self.widget(Kind::Vec, Some(label));
        self.set_label(s, shown_part(label));
        let (mut changed, mut held) = (false, false);
        self.parts(|ui| {
            ui.inside(s, |ui| {
                for (i, v) in value.iter_mut().enumerate() {
                    ui.id(i);
                    let (r, nv) = ui.drag_field("", f64::from(*v), spec, Some(AXES[i.min(3)]));
                    if r.changed {
                        *v = nv as f32;
                        changed = true;
                    }
                    held |= r.held;
                }
            })
        });
        let mut r = self.response(s, false, changed);
        r.held = held;
        r
    }

    /// A drag field showing `value`, and what input made of it.
    #[track_caller]
    fn drag_field(&mut self, label: &str, value: f64, spec: DragSpec, axis: Option<&str>) -> (Response, f64) {
        let s = self.widget(Kind::Drag, Some(label));
        self.set_label(s, shown_part(label));
        let slot = self.slot(s);
        let (id, node, input) = (slot.id, slot.node, slot.input);
        let field = slot.body.expect("a drag field has a text field");
        let handle = slot.handle.expect("a drag field has a number to drag");
        if let Some(axis) = axis {
            self.doc.set_class(node, axis, true);
        }
        let mods = self.modifiers();
        let frame = self.cx.frame;
        let cancel = self.cx.keys.iter().any(|k| k.slot == Some(s) && k.key == Key::Escape);
        let focused = self.doc.focused(self.cx.user) == Some(field);
        let st = self.cx.state.entry(id).or_default();
        let (mut v, mut changed) = (value, false);
        if let Some((x, y)) = input.press {
            st.grab = Some(((x, y), (0.0, 0.0)));
            st.value = value;
            st.moved = false;
        }
        if let (Some(((x0, _), _)), Some((x, _))) = (st.grab, input.drag) {
            let dx = x - x0;
            if st.moved || dx.abs() > DRAG_THRESHOLD {
                st.moved = true;
                let nv = spec.scrub(st.value, dx, mods.shift, mods.alt);
                if nv != v {
                    v = nv;
                    changed = true;
                }
            }
        }
        if input.released {
            st.grab = None;
        }
        // A click that didn't scrub, or Enter or a gamepad's button (activations with no press), types.
        let start = input.clicks > 0 && !st.editing && (!input.released || !st.moved);
        let mut refocus = None;
        if start {
            st.editing = true;
            st.since = frame;
        } else if st.editing && frame > st.since {
            if cancel {
                st.editing = false;
                refocus = Some(FocusFrom::Keyboard);
            } else if input.submitted || !focused {
                st.editing = false;
                if input.submitted {
                    refocus = Some(FocusFrom::Keyboard);
                }
                if let Some(nv) = self.doc.value(field).and_then(|t| spec.parse(t))
                    && nv != v
                {
                    v = nv;
                    changed = true;
                }
            }
        }
        let editing = st.editing;
        self.doc.set_class(node, "editing", editing);
        let mut buf = std::mem::take(&mut self.cx.scratch);
        buf.clear();
        spec.write(v, &mut buf);
        if let Some(text) = self.slot(s).value {
            self.doc.set_text(text, &buf);
        }
        if start {
            self.doc.set_value(field, &buf);
            self.focus_now(field, FocusFrom::Script, true);
        }
        self.cx.scratch = buf;
        if let Some(from) = refocus {
            self.focus_now(handle, from, false);
        }
        (self.response(s, false, changed), v)
    }

    /// A picker showing `preview`, which a click opens: `build` builds its popup's choices (with [`Ui::option`])
    /// while it's open. Choosing one, a press outside or Escape closes it. Returns what `build` did, if it ran.
    #[track_caller]
    pub fn combo_with<R>(&mut self, label: &str, preview: &str, build: impl FnOnce(&mut Self) -> R) -> Option<R> {
        self.popup_inner(Kind::Combo, label, preview, build).1
    }

    /// A picker of `items`, setting `current` to the index of the one chosen. Past [`SEARCH_FROM`] items, its
    /// popup starts with a search box that filters them.
    #[track_caller]
    pub fn combo<S: AsRef<str>>(&mut self, label: &str, current: &mut usize, items: &[S]) -> Response {
        self.combo_items(label, current, items.len(), |i| items[i].as_ref())
    }

    /// A picker of an enum's values (or any `Copy` values), each with its name in `options`.
    #[track_caller]
    pub fn combo_enum<T: Copy + PartialEq>(&mut self, label: &str, value: &mut T, options: &[(T, &str)]) -> Response {
        let mut i = options.iter().position(|(v, _)| v == value).unwrap_or(usize::MAX);
        let r = self.combo_items(label, &mut i, options.len(), |i| options[i].1);
        if r.changed
            && let Some(&(v, _)) = options.get(i)
        {
            *value = v;
        }
        r
    }

    #[track_caller]
    fn combo_items<'s>(
        &mut self,
        label: &str,
        current: &mut usize,
        len: usize,
        name: impl Fn(usize) -> &'s str,
    ) -> Response {
        let preview = if *current < len { name(*current) } else { "" };
        let mut changed = false;
        let (s, _) = self.parts(|ui| {
            ui.popup_inner(Kind::Combo, label, preview, |ui| {
                let id = ui.cx.slots[ui.cx.stack.last().expect("a container is open").slot as usize].id;
                let mut filter = ui.cx.filters.remove(&id).unwrap_or_default();
                if len >= SEARCH_FROM {
                    let search = ui.search_box("Search", &mut filter).0;
                    let st = ui.cx.state.entry(mix(id, 1)).or_default();
                    // Typing goes to the search box as the popup opens.
                    if !st.open {
                        st.open = true;
                        if let Some(field) = ui.slot(search).body {
                            ui.focus_now(field, FocusFrom::Script, false);
                        }
                    }
                }
                for i in 0..len {
                    let item = name(i);
                    if !filter.is_empty() && !contains_folded(item, &filter) {
                        continue;
                    }
                    ui.id(i);
                    if ui.option(item, i == *current).clicked() {
                        changed |= *current != i;
                        *current = i;
                    }
                }
                ui.cx.filters.insert(id, filter);
            })
        });
        let id = self.slot(s).id;
        if !self.cx.state.get(&id).is_some_and(|st| st.open) {
            // Closed: the search starts over next time.
            self.cx.filters.remove(&id);
            if let Some(st) = self.cx.state.get_mut(&mix(id, 1)) {
                st.open = false;
            }
        }
        self.response(s, false, changed)
    }

    /// A widget of `kind` (a picker, or anything with its parts) showing `preview` on its button, which a click
    /// opens and closes its popup with; `build` builds in the popup while it's open.
    #[track_caller]
    pub(crate) fn popup_inner<R>(
        &mut self,
        kind: Kind,
        label: &str,
        preview: &str,
        build: impl FnOnce(&mut Self) -> R,
    ) -> (u32, Option<R>) {
        let s = self.widget(kind, Some(label));
        self.set_label(s, shown_part(label));
        let slot = self.slot(s);
        let (node, clicks, value) = (slot.node, slot.input.clicks, slot.value);
        let popup = slot.body.expect("a picker has a popup");
        let handle = slot.handle.expect("a picker has a button");
        if let Some(v) = value {
            self.doc.set_text(v, preview);
        }
        let close = self.cx.escape || self.pressed_outside(node);
        let st = self.stored(s);
        if clicks % 2 == 1 {
            st.open = !st.open;
        } else if st.open && close {
            st.open = false;
        }
        let open = st.open;
        self.doc.set_class(popup, "open", open);
        if open && let Some(r) = self.doc.drawn_rect(handle) {
            self.place_popup(popup, (r.x, r.y + r.h + 2.0), r.h + 4.0);
            let width = r.w.round();
            if self.slot(s).shown != width {
                self.cx.slots[s as usize].shown = width;
                let mut buf = std::mem::take(&mut self.cx.scratch);
                buf.clear();
                _ = std::fmt::Write::write_fmt(&mut buf, format_args!("min-width: {width}px"));
                self.doc.set_attr(popup, "style", Some(&buf));
                self.cx.scratch = buf;
            }
        }
        self.cx.popups += 1;
        let r = self.inside(s, |ui| open.then(|| build(ui)));
        self.cx.popups -= 1;
        if open && self.cx.closing {
            self.stored(s).open = false;
            self.focus_now(handle, FocusFrom::Keyboard, false);
            if self.cx.popups == 0 {
                self.cx.closing = false;
            }
        }
        (s, r)
    }

    /// A choice in a picker's popup or a list, shown chosen while `selected`. Clicking it closes the popup it's in.
    #[track_caller]
    pub fn option(&mut self, label: &str, selected: bool) -> Response {
        let s = self.widget(Kind::Option, Some(label));
        self.set_label(s, shown_part(label));
        let node = self.slot(s).node;
        self.doc.set_class(node, "on", selected);
        let clicked = self.slot(s).input.clicks > 0;
        if clicked && self.cx.popups > 0 {
            self.cx.closing = true;
        }
        self.response(s, clicked, false)
    }

    /// A search or filter box for `value`, showing `hint` while it's empty.
    #[track_caller]
    pub fn search(&mut self, hint: &str, value: &mut String) -> Response {
        let (s, changed) = self.search_box(hint, value);
        self.response(s, false, changed)
    }

    #[track_caller]
    fn search_box(&mut self, hint: &str, value: &mut String) -> (u32, bool) {
        let hints = self.cx.pending_hints.take();
        let s = self.widget(Kind::Search, None);
        let field = self.slot(s).body.expect("a search box has a text field");
        self.apply_hints(s, field, hints);
        self.doc.set_attr(field, "placeholder", Some(hint));
        let edited = self.slot(s).input.edited;
        let typed = self.doc.value(field).unwrap_or("");
        let changed = edited && typed != value.as_str();
        if changed {
            value.clear();
            value.push_str(typed);
        } else if typed != value.as_str() {
            self.doc.set_value(field, value);
        }
        (s, changed)
    }
}
