//! Menus: a menu bar, its menus and submenus, their items, and context menus.

use sprig_document::{FocusFrom, NodeId};

use crate::{Kind, Response, Ui, mix, shown_part};

/// Mixed into a widget's id to make the id of its context menu.
const CONTEXT: u64 = 0xc0_7e_c7;

impl Ui<'_> {
    /// A menu bar: its [`Ui::menu`]s side by side. One opens with a click, and while it's open, moving the pointer
    /// over another opens that one instead; choosing an item, a press outside or Escape closes it.
    #[track_caller]
    pub fn menu_bar<R>(&mut self, build: impl FnOnce(&mut Self) -> R) -> R {
        let s = self.widget(Kind::MenuBar, None);
        let (id, node) = (self.slot(s).id, self.slot(s).node);
        let close = self.cx.escape || self.pressed_outside(node);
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
        let hovered = self.hovered(head);
        let alone_closes = owner.is_none() && (self.cx.escape || self.pressed_outside(node));
        let st = self.cx.state.entry(key).or_default();
        let mut pick = st.pick;
        if clicks % 2 == 1 {
            pick = if pick == id { 0 } else { id };
        } else if hovered && ((in_bar && pick != 0) || submenu) {
            pick = id;
        } else if alone_closes || (submenu && self.cx.escape) {
            pick = 0;
        }
        st.pick = pick;
        let open = pick == id;
        self.doc.set_class(node, "open", open);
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
        if self.hovered(node)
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

    /// A menu that opens where the user asks for a context menu (a right click) on element `on`, a widget's
    /// ([`Response::node`]): `build` builds its items while it's open. Returns what `build` did, if it ran.
    #[track_caller]
    pub fn context_menu<R>(&mut self, on: NodeId, build: impl FnOnce(&mut Self) -> R) -> Option<R> {
        let target = self.cx.by_node.get(&on).map(|&(s, _)| s);
        let (tid, asked) = target.map_or((0, None), |t| (self.slot(t).id, self.slot(t).input.context));
        self.cx.pending_id = Some(mix(tid, CONTEXT));
        let s = self.widget(Kind::Popup, None);
        let (id, popup) = (self.slot(s).id, self.slot(s).node);
        let close = self.cx.escape || self.pressed_outside(popup);
        let st = self.cx.state.entry(id).or_default();
        if close {
            st.open = false;
        }
        if let Some(at) = asked {
            st.open = true;
            st.pos = at;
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
            self.focus_next(on, FocusFrom::Script, false);
            if self.cx.popups == 0 {
                self.cx.closing = false;
            }
        }
        r
    }
}
