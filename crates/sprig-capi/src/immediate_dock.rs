//! Docked panels in immediate mode: the layout is its saved text, in a string the host keeps, and what the user may
//! do to it is the host's options, given each frame.

use std::cell::Cell;
use std::ffi::c_void;
use std::fmt::Write;

use sprig::im::{CloseScope, DockApp, DockLayout, PanelOptions, TabAction, Ui};

use crate::ffi::{Fail, SPRIG_ERROR_FORMAT, SprigStatus, SprigStr, handle};
use crate::immediate::{SprigUi, SprigUiResponse, invoke_with, with_ui};
use crate::immediate_widgets::{slice, string};
use crate::strings::SprigString;

/// Builds one docked panel's content, with SprigBuild's scoped-builder contract. `name` is the panel's name, valid
/// only during the call.
pub type SprigDockPanel = Option<unsafe extern "C" fn(ui: *mut SprigUi, name: SprigStr, data: *mut c_void)>;

/// Builds the host's own items at the end of panel `name`'s tab menu while it's open (sprig_ui_menu_item and the
/// like), with SprigBuild's scoped-builder contract. `name` is valid only during the call.
pub type SprigDockTabMenu = Option<unsafe extern "C" fn(ui: *mut SprigUi, name: SprigStr, data: *mut c_void)>;

/// Whether panel `name`, which the user is closing (its tab's close button or menu), may close: false keeps it,
/// to confirm unsaved work first. It builds nothing. `name` is valid only during the call.
pub type SprigDockMayClose = Option<unsafe extern "C" fn(name: SprigStr, data: *mut c_void) -> bool>;

/// A panel has a close button on its tab and Close in its tab's menu.
pub const SPRIG_DOCK_CLOSABLE: u32 = 1 << 0;
/// A panel floats in a window of its own, dropped off the dock or chosen from its tab's menu.
pub const SPRIG_DOCK_FLOATABLE: u32 = 1 << 1;
/// A panel's stack has a pin that hides it to tabs along the dock's side, when every panel in it may.
pub const SPRIG_DOCK_AUTO_HIDE: u32 = 1 << 2;
/// A panel's tab drags to another stack or a floating window.
pub const SPRIG_DOCK_MOVABLE: u32 = 1 << 3;
/// A panel's tab drags along its own strip.
pub const SPRIG_DOCK_REORDERABLE: u32 = 1 << 4;
/// What a panel may do unless the host says otherwise: what sprig_ui_dock lets every panel do.
pub const SPRIG_DOCK_DEFAULT: u32 = SPRIG_DOCK_FLOATABLE | SPRIG_DOCK_MOVABLE | SPRIG_DOCK_REORDERABLE;

/// Close, in a tab's menu: the panel.
pub const SPRIG_DOCK_ACTION_CLOSE: u32 = 1 << 0;
/// Close all but this: the other panels in its stack.
pub const SPRIG_DOCK_ACTION_CLOSE_OTHERS: u32 = 1 << 1;
/// Close all to the left: the panels before it in its stack.
pub const SPRIG_DOCK_ACTION_CLOSE_LEFT: u32 = 1 << 2;
/// Close all to the right: the panels after it in its stack.
pub const SPRIG_DOCK_ACTION_CLOSE_RIGHT: u32 = 1 << 3;
/// Close all: every panel in its stack.
pub const SPRIG_DOCK_ACTION_CLOSE_ALL: u32 = 1 << 4;
/// Float (or Dock, when it's floating).
pub const SPRIG_DOCK_ACTION_FLOAT: u32 = 1 << 5;
/// Auto-hide (or Pin, when it's hidden).
pub const SPRIG_DOCK_ACTION_AUTO_HIDE: u32 = 1 << 6;

/// What the user may do to one panel: SPRIG_DOCK_* `flags`, and the `groups` of stacks it may go in, their names
/// separated by `|` (empty for any stack). A layout's text puts a stack in a group with `#` and the group's name
/// before its brackets (`#tools[Hierarchy]`).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct SprigDockPanelOptions {
    pub name: SprigStr,
    pub flags: u32,
    pub groups: SprigStr,
}

/// What the host lets the user do to a dock. `defaults` holds for every panel not among the `panel_count`
/// `panels` (its name is not read); SPRIG_DOCK_DEFAULT keeps a dock as sprig_ui_dock draws it. `locked` freezes
/// the arrangement: tabs don't drag, float, close or hide, though they still show their panels and splitters
/// still size. `no_tab_menu` turns tabs' right-click menus off; `hidden_actions` leaves SPRIG_DOCK_ACTION_* items
/// out of them. `tab_menu` adds the host's items to a tab's menu and `may_close` has a say in what closes; either
/// may be null, and both get the `data` the panels do.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct SprigDockOptions {
    pub defaults: SprigDockPanelOptions,
    pub panels: *const SprigDockPanelOptions,
    pub panel_count: usize,
    pub locked: bool,
    pub no_tab_menu: bool,
    pub hidden_actions: u32,
    pub tab_menu: SprigDockTabMenu,
    pub may_close: SprigDockMayClose,
}

/// The built-in actions, by their SPRIG_DOCK_ACTION_* bit.
const ACTIONS: [(u32, TabAction); 7] = [
    (SPRIG_DOCK_ACTION_CLOSE, TabAction::Close(CloseScope::This)),
    (SPRIG_DOCK_ACTION_CLOSE_OTHERS, TabAction::Close(CloseScope::Others)),
    (SPRIG_DOCK_ACTION_CLOSE_LEFT, TabAction::Close(CloseScope::Left)),
    (SPRIG_DOCK_ACTION_CLOSE_RIGHT, TabAction::Close(CloseScope::Right)),
    (SPRIG_DOCK_ACTION_CLOSE_ALL, TabAction::Close(CloseScope::All)),
    (SPRIG_DOCK_ACTION_FLOAT, TabAction::Float),
    (SPRIG_DOCK_ACTION_AUTO_HIDE, TabAction::AutoHide),
];

/// A panel's options from the host's.
unsafe fn panel_options(o: &SprigDockPanelOptions) -> Result<PanelOptions, Fail> {
    let has = |flag| o.flags & flag != 0;
    let mut options = PanelOptions::new()
        .closable(has(SPRIG_DOCK_CLOSABLE))
        .floatable(has(SPRIG_DOCK_FLOATABLE))
        .auto_hide(has(SPRIG_DOCK_AUTO_HIDE))
        .movable(has(SPRIG_DOCK_MOVABLE))
        .reorderable(has(SPRIG_DOCK_REORDERABLE));
    let groups = if o.groups.len == 0 {
        ""
    } else {
        // SAFETY: the caller promises a readable groups view.
        unsafe { string(o.groups)? }
    };
    for g in groups.split('|').filter(|g| !g.is_empty()) {
        options = options.group(g);
    }
    Ok(options)
}

/// Sets the host's options on `layout`.
unsafe fn set_options(layout: &mut DockLayout, o: &SprigDockOptions) -> Result<(), Fail> {
    // SAFETY: the caller promises readable options, panels and views.
    unsafe {
        layout.set_defaults(panel_options(&o.defaults)?);
        for p in slice(o.panels, o.panel_count)? {
            layout.set_options(string(p.name)?, panel_options(p)?);
        }
    }
    layout.set_locked(o.locked);
    layout.set_tab_menu(!o.no_tab_menu);
    for (bit, action) in ACTIONS {
        layout.hide_tab_action(action, o.hidden_actions & bit != 0);
    }
    Ok(())
}

/// The host's callbacks, as a dock's app.
struct Host<'e> {
    panel: unsafe extern "C" fn(*mut SprigUi, SprigStr, *mut c_void),
    tab_menu: SprigDockTabMenu,
    may_close: SprigDockMayClose,
    data: *mut c_void,
    error: &'e Cell<SprigStatus>,
    /// A panel's name, NUL-terminated for hosts that read it as a C string.
    name: String,
}

impl Host<'_> {
    fn name(&mut self, n: &str) -> SprigStr {
        self.name.clear();
        self.name.push_str(n);
        self.name.push('\0');
        SprigStr::of_terminated(&self.name)
    }
}

impl<'d> DockApp<'d> for Host<'_> {
    fn panel(&mut self, ui: &mut Ui<'d>, name: &str) {
        let (view, panel, data) = (self.name(name), self.panel, self.data);
        // SAFETY: the callback gets the scoped bridge and a name that outlives the call.
        invoke_with(ui, self.error, |bridge| unsafe { panel(bridge, view, data) });
    }

    fn tab_menu(&mut self, ui: &mut Ui<'d>, name: &str) {
        let Some(menu) = self.tab_menu else { return };
        let (view, data) = (self.name(name), self.data);
        // SAFETY: as for a panel.
        invoke_with(ui, self.error, |bridge| unsafe { menu(bridge, view, data) });
    }

    fn may_close(&mut self, name: &str) -> bool {
        let Some(may) = self.may_close else { return true };
        let (view, data) = (self.name(name), self.data);
        // SAFETY: the callback gets a name that outlives the call, and builds nothing.
        unsafe { may(view, data) }
    }
}

/// Panels docked as `layout` says, filling the room they're given: stacks of tabs in splits, with what every
/// panel may do as SPRIG_DOCK_DEFAULT says (sprig_ui_dock_with takes the host's options). `layout` is the
/// layout's text, such as `h0.25([Hierarchy],v0.7([Scene|Game],[*Log]))`: `h` and `v` split side by side or one
/// over the other, giving the first part's share; brackets hold a stack's panels, separated by `|`, with `*` on
/// the one shown when it isn't the first; `\` escapes `[]|*\` in a name; each floating window follows after a `;`,
/// as `f`, its left, top, width and height in pixels from the dock's top left, and what's in it
/// (`;f40,30,320,240[Log]`). `panel` builds the shown panels' content, each in a scope of its own, so a panel's
/// widgets keep their state when it moves. A tab's click shows its panel; dragging it onto another stack joins it
/// (let go over its middle or between its tabs) or splits it (over an edge), and letting it go over its own
/// panel's middle, or off the dock, floats it; a floating window's bar moves it and its edges and corners size it; dragging
/// a splitter shares the room out: the string is rewritten then, and the response's `changed`
/// is set, for the host to save it. A string that isn't a layout fails with SPRIG_ERROR_FORMAT, saying where.
///
/// # Safety
/// `ui` is the current callback's builder; `id` is readable for its length; `layout` is a live string handle the
/// callback doesn't use. The callback follows SprigBuild's rules and retains no pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_ui_dock(
    ui: *mut SprigUi,
    id: SprigStr,
    layout: *mut SprigString,
    panel: SprigDockPanel,
    data: *mut c_void,
) -> SprigUiResponse {
    // SAFETY: the caller's promises are sprig_ui_dock_with's, with no options.
    unsafe { sprig_ui_dock_with(ui, id, layout, std::ptr::null(), panel, data) }
}

/// sprig_ui_dock, with the host's `options` (null for SPRIG_DOCK_DEFAULT on every panel): what each panel may do,
/// the lock, and tabs' menus. A closable panel's tab has a close button; a stack whose panels may auto-hide has a
/// pin that hides it to tabs along the dock's nearest side, where a tab's click (or the pointer resting on it)
/// slides it out over the dock, and its pin docks it back. A tab's right click (or Context Menu, Shift+F10 on a
/// focused tab) opens its menu: Close, Close all but this, Close all to the left, Close all to the right, Close all
/// (each skipping panels that can't close, and those `may_close` keeps), Float or Dock, Auto-hide or Pin, as the
/// panel's options allow (with nothing to do, an item is disabled), then the host's items. A layout's text keeps
/// stacks' groups (`#tools[Hierarchy]`) and hidden stacks: `;c`, the side (`l`, `r`, `t` or `b`) and the flyout's
/// size, where it's pinned back (zone `c` `l` `r` `t` or `b`, and share), the stack and the panels it was beside
/// (`;cl240,l0.25[Hierarchy][Scene|Log]`).
///
/// # Safety
/// As sprig_ui_dock; `options` is null or readable, with `panel_count` readable panel records and readable
/// string views, for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_ui_dock_with(
    ui: *mut SprigUi,
    id: SprigStr,
    layout: *mut SprigString,
    options: *const SprigDockOptions,
    panel: SprigDockPanel,
    data: *mut c_void,
) -> SprigUiResponse {
    // SAFETY: the caller supplies the scoped builder, a readable id, a live string, readable options and a
    // callback as described.
    unsafe {
        with_ui(ui, SprigUiResponse::default(), |ui, error| {
            let Some(panel) = panel else {
                return Err(Fail::null("panel callback"));
            };
            let mut parsed: DockLayout =
                handle(layout)?
                    .value
                    .parse()
                    .map_err(|e: sprig::components::dock::DockParseError| {
                        Fail::new(SPRIG_ERROR_FORMAT, format!("dock layout: {e}"))
                    })?;
            let mut host = Host {
                panel,
                tab_menu: None,
                may_close: None,
                data,
                error,
                name: String::new(),
            };
            if let Some(o) = options.as_ref() {
                set_options(&mut parsed, o)?;
                (host.tab_menu, host.may_close) = (o.tab_menu, o.may_close);
            }
            let response = ui.dock_with(string(id)?, &mut parsed, &mut host);
            if response.changed() {
                // Taken again: the callbacks may have used other handles, never this one.
                let text = &mut handle(layout)?.value;
                text.clear();
                _ = write!(text, "{parsed}");
            }
            Ok(response.into())
        })
    }
}
