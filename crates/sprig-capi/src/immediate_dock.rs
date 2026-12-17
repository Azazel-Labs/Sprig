//! Docked panels in immediate mode: the layout is its saved text, in a string the host keeps.

use std::ffi::c_void;
use std::fmt::Write;

use sprig::im::DockLayout;

use crate::ffi::{Fail, SPRIG_ERROR_FORMAT, SprigStr, handle};
use crate::immediate::{SprigUi, SprigUiResponse, invoke_with, with_ui};
use crate::immediate_widgets::string;
use crate::strings::SprigString;

/// Builds one docked panel's content, with SprigBuild's scoped-builder contract. `name` is the panel's name, valid
/// only during the call.
pub type SprigDockPanel = Option<unsafe extern "C" fn(ui: *mut SprigUi, name: SprigStr, data: *mut c_void)>;

/// Panels docked as `layout` says, filling the room they're given: stacks of tabs in splits. `layout` is the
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
    // SAFETY: the caller supplies the scoped builder, a readable id, a live string and a callback as described.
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
            // The panel's name, NUL-terminated for hosts that read it as a C string.
            let mut name = String::new();
            let response = ui.dock(string(id)?, &mut parsed, |ui, n| {
                name.clear();
                name.push_str(n);
                name.push('\0');
                let view = SprigStr::of_terminated(&name);
                // SAFETY: the callback gets the scoped bridge and a name that outlives the call.
                invoke_with(ui, error, |bridge| panel(bridge, view, data));
            });
            if response.changed() {
                // Taken again: the callback may have used other handles, never this one.
                let text = &mut handle(layout)?.value;
                text.clear();
                _ = write!(text, "{parsed}");
            }
            Ok(response.into())
        })
    }
}
