//! Containers, stable IDs and styling for the C immediate-mode builder.
use crate::document::SprigNode;
use crate::ffi::{Fail, SPRIG_ERROR_STATE, SPRIG_OK, SprigStatus, SprigStr};
use crate::immediate::{SprigBuild, SprigUi, SprigUiResponse, invoke, require_build, with_ui};
use crate::immediate_widgets::{finite, string, value};
use crate::input_hints::{SprigInputHints, hints_of};
use std::ffi::c_void;

/// Configures the next widget.
///
/// # Safety
/// `ui` is the current callback's builder. Strings and arrays are readable for their lengths; value
/// pointers are aligned and exclusively writable for the call. No pointers are retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_ui_class(ui: *mut SprigUi, classes: SprigStr) -> SprigStatus {
    // SAFETY: the caller supplies the scoped builder and readable/writable arguments described above.
    unsafe {
        with_ui(ui, SPRIG_ERROR_STATE, |ui, _error| {
            ui.class(string(classes)?);
            Ok(SPRIG_OK)
        })
    }
}

/// Configures the next widget.
///
/// # Safety
/// `ui` is the current callback's builder. Strings and arrays are readable for their lengths; value
/// pointers are aligned and exclusively writable for the call. No pointers are retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_ui_icon(ui: *mut SprigUi, icon: SprigStr) -> SprigStatus {
    // SAFETY: the caller supplies the scoped builder and readable/writable arguments described above.
    unsafe {
        with_ui(ui, SPRIG_ERROR_STATE, |ui, _error| {
            ui.icon(string(icon)?);
            Ok(SPRIG_OK)
        })
    }
}

/// Gives the next text field (`sprig_ui_input_text`, `sprig_ui_input_text_multiline`, `sprig_ui_search`) the
/// keyboard `hints` say: the keys Sprig's on-screen keyboard and a system keyboard show, its Enter key,
/// capitalizing and correcting. Fails when a number in `hints` isn't one this library knows.
///
/// # Safety
/// `ui` is the current callback's builder and `hints` is readable. No pointers are retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_ui_input_hints(ui: *mut SprigUi, hints: *const SprigInputHints) -> SprigStatus {
    // SAFETY: the caller supplies the scoped builder and readable hints described above.
    unsafe {
        with_ui(ui, SPRIG_ERROR_STATE, |ui, _error| {
            let hints = hints.as_ref().ok_or_else(|| Fail::null("hints"))?;
            ui.input_hints(hints_of(hints)?);
            Ok(SPRIG_OK)
        })
    }
}

/// Configures the next widget.
///
/// # Safety
/// `ui` is the current callback's builder. Strings and arrays are readable for their lengths; value
/// pointers are aligned and exclusively writable for the call. No pointers are retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_ui_id(ui: *mut SprigUi, id: u64) -> SprigStatus {
    // SAFETY: the caller supplies the scoped builder and readable/writable arguments described above.
    unsafe {
        with_ui(ui, SPRIG_ERROR_STATE, |ui, _error| {
            ui.id(id);
            Ok(SPRIG_OK)
        })
    }
}

/// Configures the next widget.
///
/// # Safety
/// `ui` is the current callback's builder. Strings and arrays are readable for their lengths; value
/// pointers are aligned and exclusively writable for the call. No pointers are retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_ui_default_open(ui: *mut SprigUi) -> SprigStatus {
    // SAFETY: the caller supplies the scoped builder and readable/writable arguments described above.
    unsafe {
        with_ui(ui, SPRIG_ERROR_STATE, |ui, _error| {
            ui.default_open();
            Ok(SPRIG_OK)
        })
    }
}

/// Configures the next widget.
///
/// # Safety
/// `ui` is the current callback's builder. Strings and arrays are readable for their lengths; value
/// pointers are aligned and exclusively writable for the call. No pointers are retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_ui_at(ui: *mut SprigUi, x: f32, y: f32) -> SprigStatus {
    // SAFETY: the caller supplies the scoped builder and readable/writable arguments described above.
    unsafe {
        with_ui(ui, SPRIG_ERROR_STATE, |ui, _error| {
            finite(x)?;
            finite(y)?;
            ui.at(x, y);
            Ok(SPRIG_OK)
        })
    }
}

/// A separator between toolbar groups.
///
/// # Safety
/// `ui` is the current callback's builder. Strings and arrays are readable for their lengths; value
/// pointers are aligned and exclusively writable for the call. No pointers are retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_ui_tool_separator(ui: *mut SprigUi) -> SprigStatus {
    // SAFETY: the caller supplies the scoped builder and readable/writable arguments described above.
    unsafe {
        with_ui(ui, SPRIG_ERROR_STATE, |ui, _error| {
            ui.tool_separator();
            Ok(SPRIG_OK)
        })
    }
}

/// Builds a row; the callback is called only when its contents are visible.
///
/// # Safety
/// `ui` is the current callback's builder. Strings and arrays are readable for their lengths; value
/// pointers are aligned and exclusively writable for the call. No pointers are retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_ui_row(ui: *mut SprigUi, build: SprigBuild, data: *mut c_void) -> SprigStatus {
    // SAFETY: the caller supplies the scoped builder and readable/writable arguments described above.
    unsafe {
        with_ui(ui, SPRIG_ERROR_STATE, |ui, _error| {
            require_build(build)?;
            ui.row(|child| invoke(child, build, data, _error));
            Ok(_error.get())
        })
    }
}

/// Builds a group; the callback is called only when its contents are visible.
///
/// # Safety
/// `ui` is the current callback's builder. Strings and arrays are readable for their lengths; value
/// pointers are aligned and exclusively writable for the call. No pointers are retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_ui_group(ui: *mut SprigUi, build: SprigBuild, data: *mut c_void) -> SprigStatus {
    // SAFETY: the caller supplies the scoped builder and readable/writable arguments described above.
    unsafe {
        with_ui(ui, SPRIG_ERROR_STATE, |ui, _error| {
            require_build(build)?;
            ui.group(|child| invoke(child, build, data, _error));
            Ok(_error.get())
        })
    }
}

/// Builds a app; the callback is called only when its contents are visible.
///
/// # Safety
/// `ui` is the current callback's builder. Strings and arrays are readable for their lengths; value
/// pointers are aligned and exclusively writable for the call. No pointers are retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_ui_app(ui: *mut SprigUi, build: SprigBuild, data: *mut c_void) -> SprigStatus {
    // SAFETY: the caller supplies the scoped builder and readable/writable arguments described above.
    unsafe {
        with_ui(ui, SPRIG_ERROR_STATE, |ui, _error| {
            require_build(build)?;
            ui.app(|child| invoke(child, build, data, _error));
            Ok(_error.get())
        })
    }
}

/// Builds a pane; the callback is called only when its contents are visible.
///
/// # Safety
/// `ui` is the current callback's builder. Strings and arrays are readable for their lengths; value
/// pointers are aligned and exclusively writable for the call. No pointers are retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_ui_pane(ui: *mut SprigUi, build: SprigBuild, data: *mut c_void) -> SprigStatus {
    // SAFETY: the caller supplies the scoped builder and readable/writable arguments described above.
    unsafe {
        with_ui(ui, SPRIG_ERROR_STATE, |ui, _error| {
            require_build(build)?;
            ui.pane(|child| invoke(child, build, data, _error));
            Ok(_error.get())
        })
    }
}

/// Builds a toolbar; the callback is called only when its contents are visible.
///
/// # Safety
/// `ui` is the current callback's builder. Strings and arrays are readable for their lengths; value
/// pointers are aligned and exclusively writable for the call. No pointers are retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_ui_toolbar(ui: *mut SprigUi, build: SprigBuild, data: *mut c_void) -> SprigStatus {
    // SAFETY: the caller supplies the scoped builder and readable/writable arguments described above.
    unsafe {
        with_ui(ui, SPRIG_ERROR_STATE, |ui, _error| {
            require_build(build)?;
            ui.toolbar(|child| invoke(child, build, data, _error));
            Ok(_error.get())
        })
    }
}

/// Builds a status bar; the callback is called only when its contents are visible.
///
/// # Safety
/// `ui` is the current callback's builder. Strings and arrays are readable for their lengths; value
/// pointers are aligned and exclusively writable for the call. No pointers are retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_ui_status_bar(ui: *mut SprigUi, build: SprigBuild, data: *mut c_void) -> SprigStatus {
    // SAFETY: the caller supplies the scoped builder and readable/writable arguments described above.
    unsafe {
        with_ui(ui, SPRIG_ERROR_STATE, |ui, _error| {
            require_build(build)?;
            ui.status_bar(|child| invoke(child, build, data, _error));
            Ok(_error.get())
        })
    }
}

/// Builds a menu bar; the callback is called only when its contents are visible.
///
/// # Safety
/// `ui` is the current callback's builder. Strings and arrays are readable for their lengths; value
/// pointers are aligned and exclusively writable for the call. No pointers are retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_ui_menu_bar(ui: *mut SprigUi, build: SprigBuild, data: *mut c_void) -> SprigStatus {
    // SAFETY: the caller supplies the scoped builder and readable/writable arguments described above.
    unsafe {
        with_ui(ui, SPRIG_ERROR_STATE, |ui, _error| {
            require_build(build)?;
            ui.menu_bar(|child| invoke(child, build, data, _error));
            Ok(_error.get())
        })
    }
}

/// Builds a props; the callback is called only when its contents are visible.
///
/// # Safety
/// `ui` is the current callback's builder. Strings and arrays are readable for their lengths; value
/// pointers are aligned and exclusively writable for the call. No pointers are retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_ui_props(ui: *mut SprigUi, build: SprigBuild, data: *mut c_void) -> SprigStatus {
    // SAFETY: the caller supplies the scoped builder and readable/writable arguments described above.
    unsafe {
        with_ui(ui, SPRIG_ERROR_STATE, |ui, _error| {
            require_build(build)?;
            ui.props(|child| invoke(child, build, data, _error));
            Ok(_error.get())
        })
    }
}

/// Builds a grid; the callback is called only when its contents are visible.
///
/// # Safety
/// `ui` is the current callback's builder. Strings and arrays are readable for their lengths; value
/// pointers are aligned and exclusively writable for the call. No pointers are retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_ui_grid(
    ui: *mut SprigUi,
    columns: u16,
    build: SprigBuild,
    data: *mut c_void,
) -> SprigStatus {
    // SAFETY: the caller supplies the scoped builder and readable/writable arguments described above.
    unsafe {
        with_ui(ui, SPRIG_ERROR_STATE, |ui, _error| {
            require_build(build)?;
            ui.grid(columns, |child| invoke(child, build, data, _error));
            Ok(_error.get())
        })
    }
}

/// Builds a scope; the callback is called only when its contents are visible.
///
/// # Safety
/// `ui` is the current callback's builder. Strings and arrays are readable for their lengths; value
/// pointers are aligned and exclusively writable for the call. No pointers are retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_ui_scope(
    ui: *mut SprigUi,
    id: u64,
    build: SprigBuild,
    data: *mut c_void,
) -> SprigStatus {
    // SAFETY: the caller supplies the scoped builder and readable/writable arguments described above.
    unsafe {
        with_ui(ui, SPRIG_ERROR_STATE, |ui, _error| {
            require_build(build)?;
            ui.scope(id, |child| invoke(child, build, data, _error));
            Ok(_error.get())
        })
    }
}

/// Builds a window; the callback is called only when its contents are visible.
///
/// # Safety
/// `ui` is the current callback's builder. Strings and arrays are readable for their lengths; value
/// pointers are aligned and exclusively writable for the call. No pointers are retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_ui_window(
    ui: *mut SprigUi,
    label: SprigStr,
    build: SprigBuild,
    data: *mut c_void,
) -> SprigStatus {
    // SAFETY: the caller supplies the scoped builder and readable/writable arguments described above.
    unsafe {
        with_ui(ui, SPRIG_ERROR_STATE, |ui, _error| {
            require_build(build)?;
            ui.window(string(label)?, |child| invoke(child, build, data, _error));
            Ok(_error.get())
        })
    }
}

/// Builds a panel; the callback is called only when its contents are visible.
///
/// # Safety
/// `ui` is the current callback's builder. Strings and arrays are readable for their lengths; value
/// pointers are aligned and exclusively writable for the call. No pointers are retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_ui_panel(
    ui: *mut SprigUi,
    label: SprigStr,
    build: SprigBuild,
    data: *mut c_void,
) -> SprigStatus {
    // SAFETY: the caller supplies the scoped builder and readable/writable arguments described above.
    unsafe {
        with_ui(ui, SPRIG_ERROR_STATE, |ui, _error| {
            require_build(build)?;
            ui.panel(string(label)?, |child| invoke(child, build, data, _error));
            Ok(_error.get())
        })
    }
}

/// Builds a collapsing; the callback is called only when its contents are visible.
///
/// # Safety
/// `ui` is the current callback's builder. Strings and arrays are readable for their lengths; value
/// pointers are aligned and exclusively writable for the call. No pointers are retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_ui_collapsing(
    ui: *mut SprigUi,
    label: SprigStr,
    build: SprigBuild,
    data: *mut c_void,
) -> SprigStatus {
    // SAFETY: the caller supplies the scoped builder and readable/writable arguments described above.
    unsafe {
        with_ui(ui, SPRIG_ERROR_STATE, |ui, _error| {
            require_build(build)?;
            ui.collapsing(string(label)?, |child| invoke(child, build, data, _error));
            Ok(_error.get())
        })
    }
}

/// Builds a tree node; the callback is called only when its contents are visible.
///
/// # Safety
/// `ui` is the current callback's builder. Strings and arrays are readable for their lengths; value
/// pointers are aligned and exclusively writable for the call. No pointers are retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_ui_tree_node(
    ui: *mut SprigUi,
    label: SprigStr,
    build: SprigBuild,
    data: *mut c_void,
) -> SprigStatus {
    // SAFETY: the caller supplies the scoped builder and readable/writable arguments described above.
    unsafe {
        with_ui(ui, SPRIG_ERROR_STATE, |ui, _error| {
            require_build(build)?;
            ui.tree_node(string(label)?, |child| invoke(child, build, data, _error));
            Ok(_error.get())
        })
    }
}

/// Builds a prop; the callback is called only when its contents are visible.
///
/// # Safety
/// `ui` is the current callback's builder. Strings and arrays are readable for their lengths; value
/// pointers are aligned and exclusively writable for the call. No pointers are retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_ui_prop(
    ui: *mut SprigUi,
    label: SprigStr,
    build: SprigBuild,
    data: *mut c_void,
) -> SprigStatus {
    // SAFETY: the caller supplies the scoped builder and readable/writable arguments described above.
    unsafe {
        with_ui(ui, SPRIG_ERROR_STATE, |ui, _error| {
            require_build(build)?;
            ui.prop(string(label)?, |child| invoke(child, build, data, _error));
            Ok(_error.get())
        })
    }
}

/// Builds a prop group; the callback is called only when its contents are visible.
///
/// # Safety
/// `ui` is the current callback's builder. Strings and arrays are readable for their lengths; value
/// pointers are aligned and exclusively writable for the call. No pointers are retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_ui_prop_group(
    ui: *mut SprigUi,
    label: SprigStr,
    build: SprigBuild,
    data: *mut c_void,
) -> SprigStatus {
    // SAFETY: the caller supplies the scoped builder and readable/writable arguments described above.
    unsafe {
        with_ui(ui, SPRIG_ERROR_STATE, |ui, _error| {
            require_build(build)?;
            ui.prop_group(string(label)?, |child| invoke(child, build, data, _error));
            Ok(_error.get())
        })
    }
}

/// Builds a tree view; the callback is called only when its contents are visible.
///
/// # Safety
/// `ui` is the current callback's builder. Strings and arrays are readable for their lengths; value
/// pointers are aligned and exclusively writable for the call. No pointers are retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_ui_tree_view(
    ui: *mut SprigUi,
    label: SprigStr,
    build: SprigBuild,
    data: *mut c_void,
) -> SprigStatus {
    // SAFETY: the caller supplies the scoped builder and readable/writable arguments described above.
    unsafe {
        with_ui(ui, SPRIG_ERROR_STATE, |ui, _error| {
            require_build(build)?;
            ui.tree_view(string(label)?, |child| invoke(child, build, data, _error));
            Ok(_error.get())
        })
    }
}

/// Builds a menu; the callback is called only when its contents are visible.
///
/// # Safety
/// `ui` is the current callback's builder. Strings and arrays are readable for their lengths; value
/// pointers are aligned and exclusively writable for the call. No pointers are retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_ui_menu(
    ui: *mut SprigUi,
    label: SprigStr,
    build: SprigBuild,
    data: *mut c_void,
) -> SprigStatus {
    // SAFETY: the caller supplies the scoped builder and readable/writable arguments described above.
    unsafe {
        with_ui(ui, SPRIG_ERROR_STATE, |ui, _error| {
            require_build(build)?;
            ui.menu(string(label)?, |child| invoke(child, build, data, _error));
            Ok(_error.get())
        })
    }
}

/// Two panes separated by a draggable splitter; fraction is updated in place.
///
/// # Safety
/// `ui` is the current callback's builder. Strings and arrays are readable for their lengths; value
/// pointers are aligned and exclusively writable for the call. No pointers are retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_ui_split_h(
    ui: *mut SprigUi,
    id: SprigStr,
    fraction: *mut f32,
    build: SprigBuild,
    data: *mut c_void,
) -> SprigStatus {
    // SAFETY: the caller supplies the scoped builder and readable/writable arguments described above.
    unsafe {
        with_ui(ui, SPRIG_ERROR_STATE, |ui, _error| {
            require_build(build)?;
            let fraction = value(fraction)?;
            finite(*fraction)?;
            ui.split_h(string(id)?, fraction, |child| invoke(child, build, data, _error));
            Ok(_error.get())
        })
    }
}

/// Two panes separated by a draggable splitter; fraction is updated in place.
///
/// # Safety
/// `ui` is the current callback's builder. Strings and arrays are readable for their lengths; value
/// pointers are aligned and exclusively writable for the call. No pointers are retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_ui_split_v(
    ui: *mut SprigUi,
    id: SprigStr,
    fraction: *mut f32,
    build: SprigBuild,
    data: *mut c_void,
) -> SprigStatus {
    // SAFETY: the caller supplies the scoped builder and readable/writable arguments described above.
    unsafe {
        with_ui(ui, SPRIG_ERROR_STATE, |ui, _error| {
            require_build(build)?;
            let fraction = value(fraction)?;
            finite(*fraction)?;
            ui.split_v(string(id)?, fraction, |child| invoke(child, build, data, _error));
            Ok(_error.get())
        })
    }
}

/// A custom combo popup.
///
/// # Safety
/// `ui` is the current callback's builder. Strings and arrays are readable for their lengths; value
/// pointers are aligned and exclusively writable for the call. No pointers are retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_ui_combo_with(
    ui: *mut SprigUi,
    label: SprigStr,
    preview: SprigStr,
    build: SprigBuild,
    data: *mut c_void,
) -> SprigStatus {
    // SAFETY: the caller supplies the scoped builder and readable/writable arguments described above.
    unsafe {
        with_ui(ui, SPRIG_ERROR_STATE, |ui, _error| {
            require_build(build)?;
            ui.combo_with(string(label)?, string(preview)?, |child| {
                invoke(child, build, data, _error)
            });
            Ok(_error.get())
        })
    }
}

/// A selectable tree row; children are built only while expanded.
///
/// # Safety
/// `ui` is the current callback's builder. Strings and arrays are readable for their lengths; value
/// pointers are aligned and exclusively writable for the call. No pointers are retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_ui_tree_item(
    ui: *mut SprigUi,
    label: SprigStr,
    selected: bool,
    leaf: bool,
    build: SprigBuild,
    data: *mut c_void,
) -> SprigUiResponse {
    // SAFETY: the caller supplies the scoped builder and readable/writable arguments described above.
    unsafe {
        with_ui(ui, SprigUiResponse::default(), |ui, _error| {
            require_build(build)?;
            Ok(ui
                .tree_item(string(label)?, selected, leaf, |child| {
                    invoke(child, build, data, _error)
                })
                .into())
        })
    }
}

/// A context menu attached to a node in this document.
///
/// # Safety
/// `ui` is the current callback's builder. Strings and arrays are readable for their lengths; value
/// pointers are aligned and exclusively writable for the call. No pointers are retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprig_ui_context_menu(
    ui: *mut SprigUi,
    on: SprigNode,
    build: SprigBuild,
    data: *mut c_void,
) -> SprigStatus {
    // SAFETY: the caller supplies the scoped builder and readable/writable arguments described above.
    unsafe {
        with_ui(ui, SPRIG_ERROR_STATE, |ui, _error| {
            require_build(build)?;
            let node = sprig::NodeId::from_bits(on).ok_or_else(|| Fail::range("invalid node"))?;
            if ui.document().tree().get(node).is_none() {
                return Err(Fail::range("context menu node is stale"));
            }
            ui.context_menu(node, |child| invoke(child, build, data, _error));
            Ok(_error.get())
        })
    }
}
