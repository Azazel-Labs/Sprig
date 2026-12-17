//! Menus: a menu bar, its menus and submenus, their items, and context menus.

use sprig_components::menu::{self, Focus};
use sprig_document::{Document, EventKind, FocusFrom, Key, NodeId};

use crate::{Context, Kind, Response, Ui, mix, shown_part};

/// Mixed into a widget's id to make the id of its context menu.
const CONTEXT: u64 = 0xc0_7e_c7;

impl Ui<'_> {
    /// A menu bar: its [`Ui::menu`]s side by side. One opens with a click, and while it's open, moving the pointer
    /// over another opens that one instead; choosing an item, a press outside or Escape closes it.
    #[track_caller]
    pub fn menu_bar<R>(&mut self, build: impl FnOnce(&mut Self) -> R) -> R {
        let s = self.widget(Kind::MenuBar, None);
        let (id, node) = (self.slot(s).id, self.slot(s).node);
        let close = self.pressed_outside(node);
        let st = self.cx.state.entry(id).or_default();
        if close {
            st.pick = 0;
        }
        self.cx.menu_owners.push((id, true));
        let r = self.inside(s, build);
        self.cx.menu_owners.pop();
        if self.cx.closing {
            self.cx.state.entry(id).or_default().pick = 0;
            if self.cx.popups == 0 {
                self.cx.closing = false;
            }
        }
        // The pointer moving to another menu, or an item chosen, changes which is open after the menus before it
        // were built.
        let pick = self.cx.state.get(&id).map_or(0, |st| st.pick);
        for i in 0..self.slot(s).children.len() {
            let c = self.slot(s).children[i];
            let menu = &self.cx.slots[c as usize];
            if menu.kind == Kind::Menu {
                let (node, open) = (menu.node, menu.id == pick);
                self.doc.set_class(node, "open", open);
            }
        }
        r
    }

    /// A menu: a header that opens a popup of what `build` builds (items, separators and submenus) while it's
    /// open. In a menu bar it opens below its header; in another menu it's a submenu, opening beside it when the
    /// pointer is over it. Returns what `build` did, if it ran.
    #[track_caller]
    pub fn menu<R>(&mut self, label: &str, build: impl FnOnce(&mut Self) -> R) -> Option<R> {
        let s = self.widget(Kind::Menu, Some(label));
        self.set_label(s, shown_part(label));
        let slot = self.slot(s);
        let (id, node, clicks) = (slot.id, slot.node, slot.input.clicks);
        let head = slot.handle.expect("a menu has a header");
        let popup = slot.body.expect("a menu has a popup");
        let owner = self.cx.menu_owners.last().copied();
        let in_bar = owner.is_some_and(|(_, bar)| bar);
        let submenu = owner.is_some_and(|(_, bar)| !bar);
        let key = owner.map_or(id, |(o, _)| o);
        let hovered = self.cx.menu_hover && self.hovered(head);
        let alone_closes = owner.is_none() && self.pressed_outside(node);
        let st = self.cx.state.entry(key).or_default();
        let mut pick = st.pick;
        if clicks % 2 == 1 {
            pick = if pick == id { 0 } else { id };
        } else if hovered && ((in_bar && pick != 0) || submenu) {
            pick = id;
        } else if alone_closes {
            pick = 0;
        }
        st.pick = pick;
        let open = pick == id;
        self.doc.set_class(node, "open", open);
        menu::tab_stop(self.doc, node);
        if open && clicks > 0 {
            self.cx.menu_nav.defer(
                self.cx.user,
                Focus::Edge {
                    popup,
                    last: false,
                    fallback: Some(head),
                },
            );
        }
        if open && let Some(r) = self.doc.drawn_rect(head) {
            if submenu {
                self.place_popup(popup, (r.x + r.w, r.y - 5.0), 0.0);
            } else {
                self.place_popup(popup, (r.x, r.y + r.h), r.h);
            }
        }
        self.cx.menu_owners.push((id, false));
        self.cx.popups += 1;
        let r = self.inside(s, |ui| open.then(|| build(ui)));
        self.cx.popups -= 1;
        self.cx.menu_owners.pop();
        if self.cx.closing {
            let st = self.cx.state.entry(key).or_default();
            if st.pick == id {
                st.pick = 0;
                self.doc.set_class(node, "open", false);
                if !submenu {
                    self.cx.menu_nav.defer(self.cx.user, Focus::Node(head));
                }
            }
            if self.cx.popups == 0 {
                self.cx.closing = false;
            }
        }
        r
    }

    /// A menu's item, showing `shortcut` (its keys' text, or `""`) at its end. Choosing it closes the menus it's in.
    #[track_caller]
    pub fn menu_item(&mut self, label: &str, shortcut: &str) -> Response {
        let s = self.item(label, shortcut);
        let clicked = self.slot(s).input.clicks > 0;
        self.response(s, clicked, false)
    }

    /// A menu's item with a mark for `value`, which choosing it turns over.
    #[track_caller]
    pub fn menu_check(&mut self, label: &str, shortcut: &str, value: &mut bool) -> Response {
        let s = self.item(label, shortcut);
        let flips = self.slot(s).input.clicks;
        if flips % 2 == 1 {
            *value = !*value;
        }
        let node = self.slot(s).node;
        self.doc.set_class(node, "on", *value);
        self.response(s, flips > 0, flips % 2 == 1)
    }

    #[track_caller]
    fn item(&mut self, label: &str, shortcut: &str) -> u32 {
        let s = self.widget(Kind::MenuItem, Some(label));
        self.set_label(s, shown_part(label));
        let slot = self.slot(s);
        let (node, value, clicks) = (slot.node, slot.value, slot.input.clicks);
        if let Some(v) = value {
            self.doc.set_text(v, shortcut);
        }
        // The pointer over an item of a menu closes a submenu open beside it.
        if self.cx.menu_hover
            && self.hovered(node)
            && let Some(&(owner, false)) = self.cx.menu_owners.last()
            && let Some(st) = self.cx.state.get_mut(&owner)
        {
            st.pick = 0;
        }
        if clicks > 0 {
            self.cx.closing = true;
        }
        s
    }

    /// A menu requested by right click, Context Menu or Shift+F10 on element `on`, a widget's
    /// ([`Response::node`]): `build` builds its items while it's open. Returns what `build` did, if it ran.
    #[track_caller]
    pub fn context_menu<R>(&mut self, on: NodeId, build: impl FnOnce(&mut Self) -> R) -> Option<R> {
        let target = self.cx.by_node.get(&on).map(|&(s, _)| s);
        let (tid, asked) = target.map_or((0, None), |t| (self.slot(t).id, self.slot(t).input.context));
        self.cx.pending_id = Some(mix(tid, CONTEXT));
        let s = self.widget(Kind::Popup, None);
        let (id, popup) = (self.slot(s).id, self.slot(s).node);
        self.doc.set_attr(popup, "navkeys", Some("app"));
        // A context popup's invoking element is not necessarily its DOM ancestor.
        self.cx.state.entry(id).or_default().back = Some(on);
        // Escape closes it from outside too (its items all disabled, focus stays on what it's for); inside, the
        // menu keys close one level at a time.
        let focus_in = self.doc.focused(self.cx.user).is_some_and(|f| self.contains(popup, f));
        let close = self.pressed_outside(popup) || (self.cx.escape && !focus_in);
        let st = self.cx.state.entry(id).or_default();
        if close {
            st.open = false;
        }
        if let Some(at) = asked {
            st.open = true;
            st.pos = at;
            self.cx.menu_nav.defer(
                self.cx.user,
                Focus::Edge {
                    popup,
                    last: false,
                    fallback: Some(on),
                },
            );
        }
        let (open, at) = (st.open, st.pos);
        self.doc.set_class(popup, "open", open);
        if open {
            self.place_popup(popup, at, 0.0);
        }
        self.cx.menu_owners.push((id, false));
        self.cx.popups += 1;
        let r = self.inside(s, |ui| open.then(|| build(ui)));
        self.cx.popups -= 1;
        self.cx.menu_owners.pop();
        if open && self.cx.closing {
            self.cx.state.entry(id).or_default().open = false;
            self.doc.set_class(popup, "open", false);
            self.focus_now(on, FocusFrom::Script, false);
            if self.cx.popups == 0 {
                self.cx.closing = false;
            }
        }
        r
    }
}

impl Context {
    fn menu_owner(&self, s: u32) -> u64 {
        let mut p = self.slots[s as usize].parent;
        while p != crate::ROOT {
            let slot = &self.slots[p as usize];
            if matches!(slot.kind, Kind::MenuBar | Kind::Menu | Kind::Popup) {
                return slot.id;
            }
            p = slot.parent;
        }
        self.slots[s as usize].id
    }

    fn set_menu_open(&mut self, doc: &mut Document, node: NodeId, open: bool) {
        let Some(&(s, _)) = self.by_node.get(&node) else { return };
        let slot = &self.slots[s as usize];
        let id = slot.id;
        if slot.kind == Kind::Popup {
            self.state.entry(id).or_default().open = open;
        } else if slot.kind == Kind::Menu {
            let owner = self.menu_owner(s);
            let state = self.state.entry(owner).or_default();
            if open {
                state.pick = id;
            } else if state.pick == id {
                state.pick = 0;
            }
        } else {
            return;
        }
        doc.set_class(node, "open", open);
    }

    pub(crate) fn menu_keys(&mut self, doc: &mut Document) {
        for k in 0..self.menu_events.len() {
            let (event, slot) = self.menu_events[k].clone();
            let user = event.user;
            if matches!(event.kind, EventKind::Press { .. } | EventKind::ContextMenu { .. }) {
                self.menu_nav.cancel(user);
                if matches!(event.kind, EventKind::ContextMenu { keyboard: true, .. }) {
                    self.menu_nav.keyboard(doc);
                } else {
                    self.menu_nav.pointer();
                }
                continue;
            }
            let Some(s) = slot else { continue };
            let slot = &self.slots[s as usize];
            let node = if slot.kind == Kind::Menu {
                slot.handle.unwrap_or(slot.node)
            } else {
                slot.node
            };
            let original = node;
            let node = self.menu_nav.target(doc, user, original);
            let enter = matches!(event.kind, EventKind::Key { key: Key::Enter, .. });
            let command = match event.kind {
                EventKind::Key { key, shift } => {
                    self.menu_nav.reset_search(user);
                    menu::key(doc, node, key, shift)
                }
                EventKind::Text { ref text, time } => self.menu_nav.text(doc, user, node, text, time),
                _ => None,
            };
            let Some(mut command) = command else {
                if enter
                    && node != original
                    && menu::has_class(doc, node, "sp-mitem")
                    && let Some(&(to, _)) = self.by_node.get(&node)
                    && self.slots[s as usize].input.clicks > 0
                {
                    self.slots[s as usize].input.clicks -= 1;
                    self.slots[to as usize].input.clicks += 1;
                    self.touched.push(to);
                }
                continue;
            };
            self.menu_nav.keyboard(doc);
            if enter {
                self.slots[s as usize].input.clicks = 0;
            }
            if let Some(close) = command.close {
                if let Some(&(c, _)) = self.by_node.get(&close)
                    && self.slots[c as usize].kind == Kind::Popup
                {
                    let back = self.state.get(&self.slots[c as usize].id).and_then(|s| s.back);
                    match &mut command.focus {
                        Focus::Restore(to) => *to = back,
                        Focus::Exit { from, .. } => *from = back,
                        _ => {}
                    }
                }
                let children: Vec<_> = doc.tree().descendants(close).collect();
                for child in children {
                    self.set_menu_open(doc, child, false);
                }
                self.set_menu_open(doc, close, false);
            }
            if let Some(open) = command.open {
                self.set_menu_open(doc, open, true);
            }
            self.menu_nav.defer(user, command.focus);
        }
        self.menu_hover = self.menu_nav.allow_hover(doc);
    }
}
