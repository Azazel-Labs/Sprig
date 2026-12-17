//! What the app lets the user do to its panels: each panel's [`PanelOptions`], the layout's lock, the closes a
//! tab's menu offers ([`CloseScope`]) and the menu's built-in actions ([`TabAction`]).

use super::{Dock, DockLayout};

/// What the user may do to a panel, set with [`DockLayout::set_options`] (one panel) or
/// [`DockLayout::set_defaults`] (every panel without its own). The defaults keep a dock as it always was: tabs
/// move, reorder and float, and nothing closes or hides.
#[derive(Clone, Debug, PartialEq)]
pub struct PanelOptions {
    /// It has a close button on its tab and Close in its tab's menu ([`DockLayout::close`]). Off by default.
    pub closable: bool,
    /// It floats in a window of its own, dropped off the dock or chosen from its tab's menu. On by default.
    pub floatable: bool,
    /// Its stack has a pin button that hides it to tabs along the dock's side ([`DockLayout::unpin`]), when every
    /// panel in the stack may. Off by default.
    pub auto_hide: bool,
    /// Its tab drags to another stack (or a floating window). On by default.
    pub movable: bool,
    /// Its tab drags along its own strip. On by default.
    pub reorderable: bool,
    /// The groups of stacks ([`Dock::stack_in`]) it may go in; none means any stack.
    pub groups: Vec<String>,
}

impl Default for PanelOptions {
    fn default() -> Self {
        PanelOptions {
            closable: false,
            floatable: true,
            auto_hide: false,
            movable: true,
            reorderable: true,
            groups: Vec::new(),
        }
    }
}

impl PanelOptions {
    /// The default options.
    pub fn new() -> Self {
        Self::default()
    }

    /// With [`PanelOptions::closable`] set.
    pub fn closable(mut self, on: bool) -> Self {
        self.closable = on;
        self
    }

    /// With [`PanelOptions::floatable`] set.
    pub fn floatable(mut self, on: bool) -> Self {
        self.floatable = on;
        self
    }

    /// With [`PanelOptions::auto_hide`] set.
    pub fn auto_hide(mut self, on: bool) -> Self {
        self.auto_hide = on;
        self
    }

    /// With [`PanelOptions::movable`] set.
    pub fn movable(mut self, on: bool) -> Self {
        self.movable = on;
        self
    }

    /// With [`PanelOptions::reorderable`] set.
    pub fn reorderable(mut self, on: bool) -> Self {
        self.reorderable = on;
        self
    }

    /// Allowed in `group` too ([`PanelOptions::groups`]).
    pub fn group(mut self, group: &str) -> Self {
        self.groups.push(group.to_owned());
        self
    }

    /// Whether it may go in a stack of `group`.
    pub fn allows(&self, group: Option<&str>) -> bool {
        self.groups.is_empty() || group.is_some_and(|g| self.groups.iter().any(|x| x == g))
    }
}

/// Which of a tab's stack the close actions of its menu close: each skips panels that aren't closable.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CloseScope {
    /// The panel itself.
    This,
    /// Every other panel in its stack.
    Others,
    /// The panels before it in its stack.
    Left,
    /// The panels after it in its stack.
    Right,
    /// Every panel in its stack.
    All,
}

/// A built-in action of a tab's menu, which [`DockLayout::hide_tab_action`] leaves out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TabAction {
    /// Closes the panels a [`CloseScope`] says.
    Close(CloseScope),
    /// Floats the panel in a window of its own, or docks a floating one back.
    Float,
    /// Hides the panel's stack to the dock's side, or pins a hidden one back.
    AutoHide,
}

impl TabAction {
    /// Every built-in action, in the order a tab's menu lists them.
    pub const ALL: [TabAction; 7] = [
        TabAction::Close(CloseScope::This),
        TabAction::Close(CloseScope::Others),
        TabAction::Close(CloseScope::Left),
        TabAction::Close(CloseScope::Right),
        TabAction::Close(CloseScope::All),
        TabAction::Float,
        TabAction::AutoHide,
    ];
}

impl DockLayout {
    /// `panel`'s options: its own, or the defaults.
    pub fn options(&self, panel: &str) -> &PanelOptions {
        self.options.get(panel).unwrap_or(&self.defaults)
    }

    /// Sets `panel`'s own options.
    pub fn set_options(&mut self, panel: &str, options: PanelOptions) {
        self.options.insert(panel.to_owned(), options);
    }

    /// With `panel`'s own options set: [`DockLayout::set_options`] for building a layout.
    pub fn with_options(mut self, panel: &str, options: PanelOptions) -> Self {
        self.set_options(panel, options);
        self
    }

    /// Sets the options of every panel without its own.
    pub fn set_defaults(&mut self, options: PanelOptions) {
        self.defaults = options;
    }

    /// With the defaults set: [`DockLayout::set_defaults`] for building a layout.
    pub fn with_defaults(mut self, options: PanelOptions) -> Self {
        self.defaults = options;
        self
    }

    /// Freezes the arrangement, or lets it change again: while locked, no tab drags, floats, docks, hides, pins
    /// or closes (by the user or by these methods, which return false), but tabs still show their panels and
    /// splitters and floating windows still size.
    pub fn set_locked(&mut self, locked: bool) {
        self.locked = locked;
    }

    /// Whether the arrangement is frozen ([`DockLayout::set_locked`]).
    pub fn locked(&self) -> bool {
        self.locked
    }

    /// Turns tabs' menus on (the default) or off.
    pub fn set_tab_menu(&mut self, on: bool) {
        self.tab_menu = on;
    }

    /// Whether a tab's right click, Context Menu or Shift+F10 opens its menu.
    pub fn tab_menu(&self) -> bool {
        self.tab_menu
    }

    /// Leaves built-in `action` out of tabs' menus, or puts it back.
    pub fn hide_tab_action(&mut self, action: TabAction, hidden: bool) {
        self.hidden_actions.retain(|a| *a != action);
        if hidden {
            self.hidden_actions.push(action);
        }
    }

    /// The built-in actions left out of tabs' menus.
    pub fn hidden_tab_actions(&self) -> &[TabAction] {
        &self.hidden_actions
    }

    /// The built-in actions `panel`'s tab menu lists, in order, each with its label and whether it can be chosen
    /// now: those its options don't allow, or the app hid, are left out; those with nothing to do (no closable
    /// panel to its left, a locked layout) are listed but can't be chosen.
    pub fn tab_actions(&self, panel: &str) -> Vec<(TabAction, &'static str, bool)> {
        let o = self.options(panel);
        let hidden = self.collapsed_holding(panel).is_some();
        let mut out = Vec::new();
        for a in TabAction::ALL {
            if self.hidden_actions.contains(&a) {
                continue;
            }
            let item = match a {
                TabAction::Close(CloseScope::This) if o.closable => Some(("Close", true)),
                TabAction::Close(CloseScope::This) => None,
                TabAction::Close(scope) => {
                    let label = match scope {
                        CloseScope::Others => "Close all but this",
                        CloseScope::Left => "Close all to the left",
                        CloseScope::Right => "Close all to the right",
                        _ => "Close all",
                    };
                    Some((label, !self.to_close(panel, scope).is_empty()))
                }
                TabAction::Float if self.is_floating(panel) => Some(("Dock", o.movable)),
                TabAction::Float if o.floatable && !hidden => Some(("Float", o.movable)),
                TabAction::Float => None,
                TabAction::AutoHide if hidden => Some(("Pin", true)),
                TabAction::AutoHide if self.may_hide(panel) => Some(("Auto-hide", true)),
                TabAction::AutoHide => None,
            };
            if let Some((label, can)) = item {
                out.push((a, label, can && !self.locked));
            }
        }
        out
    }

    /// Whether `panel` may move into a stack of `group`: the layout isn't locked, and its options let it move
    /// and go in the group.
    pub(crate) fn may_enter(&self, panel: &str, group: Option<&str>) -> bool {
        let o = self.options(panel);
        !self.locked && (o.movable || !self.contains(panel)) && o.allows(group)
    }

    /// The panels closing `panel`'s `scope` would close: the closable ones, none while locked.
    pub fn to_close(&self, panel: &str, scope: CloseScope) -> Vec<String> {
        let Some(Dock::Stack { panels, .. }) = self.stack_holding(panel).filter(|_| !self.locked) else {
            return Vec::new();
        };
        let at = panels.iter().position(|p| p == panel).expect("its stack holds it");
        panels
            .iter()
            .enumerate()
            .filter(|&(i, _)| match scope {
                CloseScope::This => i == at,
                CloseScope::Others => i != at,
                CloseScope::Left => i < at,
                CloseScope::Right => i > at,
                CloseScope::All => true,
            })
            .map(|(_, p)| p)
            .filter(|p| self.options(p).closable)
            .cloned()
            .collect()
    }

    /// Closes the panels of `panel`'s `scope` that are closable and that `may_close` lets go (asked one at a
    /// time, to confirm unsaved work): returns those it closed, in their order.
    pub fn close_with(
        &mut self,
        panel: &str,
        scope: CloseScope,
        mut may_close: impl FnMut(&str) -> bool,
    ) -> Vec<String> {
        let mut closed = self.to_close(panel, scope);
        closed.retain(|p| may_close(p));
        for p in &closed {
            self.take_out(p);
        }
        closed
    }

    /// Closes `panel` as its tab's close button does: false, changing nothing, when it isn't closable, or isn't
    /// in the layout, or the layout is locked. ([`DockLayout::remove`] takes out any panel.)
    pub fn close(&mut self, panel: &str) -> bool {
        !self.close_with(panel, CloseScope::This, |_| true).is_empty()
    }

    /// Closes every closable panel in `panel`'s stack but it: returns those it closed.
    pub fn close_others(&mut self, panel: &str) -> Vec<String> {
        self.close_with(panel, CloseScope::Others, |_| true)
    }

    /// Closes the closable panels before `panel` in its stack: returns those it closed.
    pub fn close_left(&mut self, panel: &str) -> Vec<String> {
        self.close_with(panel, CloseScope::Left, |_| true)
    }

    /// Closes the closable panels after `panel` in its stack: returns those it closed.
    pub fn close_right(&mut self, panel: &str) -> Vec<String> {
        self.close_with(panel, CloseScope::Right, |_| true)
    }

    /// Closes every closable panel in `panel`'s stack: returns those it closed.
    pub fn close_all(&mut self, panel: &str) -> Vec<String> {
        self.close_with(panel, CloseScope::All, |_| true)
    }
}
