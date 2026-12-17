//! A dock's hidden stacks: their tabs along the dock's sides, and the flyouts that slide out showing them.

use std::fmt::Write;

use sprig_components::dock::{Dock, Side};
use sprig_components::{Edge, FLYOUT_HOVER_FRAMES, FLYOUT_LEAVE_FRAMES, FLYOUT_SLIDE_FRAMES};

use sprig_document::NodeId;

use crate::dock::{Change, Walk};
use crate::{Kind, Ui, hash_str, shown_part};

/// A side's strip of tabs: its element, and each tab's hidden stack (by number) and element.
type Strip = (NodeId, Vec<(usize, NodeId)>);

/// The least a flyout is sized across.
const FLYOUT_MIN: f32 = 80.0;

impl<'d> Ui<'d> {
    /// The strips of hidden tabs along dock `s`'s sides, and each hidden stack's flyout. Which hidden panel is out
    /// (and whether it stays out when the pointer leaves) is kept in the dock's state.
    pub(crate) fn dock_sides(&mut self, s: u32, walk: &mut Walk<'_, '_, 'd>) {
        let layout = walk.layout;
        let collapsed = layout.collapsed();
        let frame = self.cx.frame;
        // The open panel, by its name's hash (0 for none), and whether it stays.
        let (mut open, mut stays) = {
            let st = self.stored(s);
            (st.pick, st.moved)
        };
        if open != 0
            && !layout
                .panels()
                .iter()
                .any(|p| hash_str(p) == open && layout.collapsed_holding(p).is_some())
        {
            open = 0;
        }
        let mut strips: [Option<Strip>; 4] = Default::default();
        for (i, side) in Side::ALL.into_iter().enumerate() {
            let has = collapsed.iter().any(|c| c.side == side);
            let class = match side {
                Side::Left => "side-left",
                Side::Right => "side-right",
                Side::Top => "side-top",
                Side::Bottom => "side-bottom",
            };
            self.doc.set_class(walk.dock, class, has);
            if !has {
                continue;
            }
            let strip = self.widget(Kind::DockSide, None);
            let node = self.slot(strip).node;
            self.doc.set_class(node, side.class(), true);
            let mut tabs = Vec::new();
            self.inside(strip, |ui| {
                for (k, hidden) in collapsed.iter().enumerate().filter(|(_, c)| c.side == side) {
                    let Dock::Stack { panels, .. } = &hidden.dock else {
                        continue;
                    };
                    let first = walk.count + collapsed[..k].iter().map(|c| count(&c.dock)).sum::<usize>();
                    let gap = collapsed[..k].iter().any(|c| c.side == side);
                    for (j, panel) in panels.iter().enumerate() {
                        ui.id(panel.as_str());
                        let (t, clicked) = ui.dock_tab(Kind::DockSideTab, panel, first + j, node, walk);
                        let tab = ui.slot(t).node;
                        let hovered = ui.hovered(tab);
                        ui.doc.set_class(tab, "gap", gap && j == 0);
                        ui.doc.set_class(tab, "on", open == hash_str(panel));
                        // A click, Enter or Space slides it out to stay, or back if it's out.
                        if clicked {
                            if open == hash_str(panel) {
                                open = 0;
                            } else {
                                (open, stays) = (hash_str(panel), true);
                                walk.changes.push(Change::Select(panel.clone()));
                            }
                        }
                        // The pointer resting on it slides it out.
                        let st = ui.stored(t);
                        if !hovered {
                            st.since = frame;
                        } else if frame >= st.since + u64::from(FLYOUT_HOVER_FRAMES) && open != hash_str(panel) {
                            stays &= open != 0;
                            open = hash_str(panel);
                            walk.changes.push(Change::Select(panel.clone()));
                        }
                        tabs.push((k, tab));
                    }
                }
            });
            strips[i] = Some((node, tabs));
        }
        walk.count += collapsed.iter().map(|c| count(&c.dock)).sum::<usize>();
        for (k, hidden) in collapsed.iter().enumerate() {
            let Dock::Stack { panels, current, .. } = &hidden.dock else {
                continue;
            };
            let side_at = Side::ALL.iter().position(|&x| x == hidden.side).unwrap_or(0);
            let Some((strip, tabs)) = strips[side_at].clone() else {
                continue;
            };
            let mine = panels.iter().any(|p| hash_str(p) == open);
            let f = self.widget(Kind::DockFlyout, None);
            let fly = self.slot(f).node;
            self.doc.set_class(fly, hidden.side.class(), true);
            self.doc.set_class(fly, "open", mine);
            let near = self.hovered(fly) || tabs.iter().any(|&(j, t)| j == k && self.hovered(t));
            let pressed_out = self
                .cx
                .presses
                .iter()
                .any(|&p| !self.contains(fly, p) && !self.contains(strip, p));
            let pressed_in = self.cx.presses.iter().any(|&p| self.contains(fly, p));
            let escape = self.cx.escape;
            let st = self.stored(f);
            if mine {
                st.value = frame as f64;
                st.open = true;
                if near {
                    st.since = frame;
                }
                if pressed_in {
                    stays = true;
                }
                let away = frame >= st.since + u64::from(FLYOUT_LEAVE_FRAMES) && !stays;
                if pressed_out || escape || away {
                    open = 0;
                }
            } else {
                st.since = frame;
            }
            let shut = !mine && (!st.open || frame >= st.value as u64 + u64::from(FLYOUT_SLIDE_FRAMES));
            let size = hidden.size;
            let resized = st.rect[0] != size;
            st.rect[0] = size;
            self.doc.set_class(fly, "shut", shut);
            if resized {
                let mut buf = std::mem::take(&mut self.cx.scratch);
                buf.clear();
                _ = write!(
                    buf,
                    "{}: {size}px",
                    if hidden.side.upright() { "width" } else { "height" }
                );
                self.doc.set_attr(fly, "style", Some(&buf));
                self.cx.scratch = buf;
            }
            let first = walk.count - collapsed[k..].iter().map(|c| count(&c.dock)).sum::<usize>();
            self.inside(f, |ui| {
                // The bar: the shown panel's name, dragged to take it out, and the pin that docks it back.
                let shown = panels.get(*current).map_or("", String::as_str);
                let bar = ui.widget(Kind::DockFlyoutBar, None);
                ui.set_label(bar, shown_part(shown));
                let slot = ui.slot(bar);
                let (bar_node, held, input) = (slot.node, slot.held, slot.input);
                let st = ui.stored(bar);
                if let Some(p) = input.press {
                    st.grab = Some((p, p));
                    st.moved = false;
                }
                let o = layout.options(shown);
                let drags = !layout.locked() && (o.movable || o.reorderable);
                if let (Some(p), Some((from, _))) = (input.drag, st.grab) {
                    st.moved |= drags && (p.0 - from.0).hypot(p.1 - from.1) > sprig_components::DRAG_THRESHOLD;
                    st.grab = Some((from, p));
                }
                let dropped = input.released || !held;
                if st.moved
                    && let Some((_, at)) = st.grab
                {
                    walk.drag = Some(crate::dock::Dragging {
                        panel: first + *current,
                        at,
                        dropped,
                    });
                }
                if dropped {
                    st.grab = None;
                    st.moved = false;
                }
                ui.doc.set_class(bar_node, "held", held);
                ui.inside(bar, |ui| {
                    let p = ui.widget(Kind::DockPin, None);
                    let pin = ui.slot(p).node;
                    ui.doc.set_attr(pin, "title", Some("Dock"));
                    if ui.slot(p).input.clicks > 0 {
                        walk.changes.push(Change::Pin(shown.to_owned()));
                    }
                });
                // The shown panel, built while the flyout is out or sliding.
                if !shut && !shown.is_empty() {
                    ui.dock_body(shown, walk);
                }
                // Its inner edge sizes it.
                let edge = match hidden.side {
                    Side::Left => Edge::Right,
                    Side::Right => Edge::Left,
                    Side::Top => Edge::Bottom,
                    Side::Bottom => Edge::Top,
                };
                let e = ui.widget(Kind::ResizeEdge, None);
                let slot = ui.slot(e);
                let (edge_node, held, input) = (slot.node, slot.held, slot.input);
                ui.doc.set_class(edge_node, edge.class(), true);
                ui.doc.set_class(edge_node, "held", held);
                let dock_size = ui
                    .doc
                    .element_rect(walk.dock)
                    .map_or(f32::INFINITY, |r| if hidden.side.upright() { r.w } else { r.h });
                let st = ui.stored(e);
                if let Some(at) = input.press {
                    st.grab = Some((at, at));
                    st.rect[0] = size;
                }
                if let (Some((from, _)), Some(at)) = (st.grab, input.drag) {
                    let by = match hidden.side {
                        Side::Left => at.0 - from.0,
                        Side::Right => from.0 - at.0,
                        Side::Top => at.1 - from.1,
                        Side::Bottom => from.1 - at.1,
                    };
                    let now = (st.rect[0] + by).round().min(dock_size - 48.0).max(FLYOUT_MIN);
                    if now != size {
                        walk.changes.push(Change::Size(k, now));
                    }
                }
                if input.released {
                    st.grab = None;
                }
            });
        }
        let st = self.stored(s);
        (st.pick, st.moved) = (open, stays && open != 0);
    }
}

/// How many panels a stack holds.
fn count(d: &Dock) -> usize {
    match d {
        Dock::Stack { panels, .. } => panels.len(),
        Dock::Split { first, second, .. } => count(first) + count(second),
    }
}
